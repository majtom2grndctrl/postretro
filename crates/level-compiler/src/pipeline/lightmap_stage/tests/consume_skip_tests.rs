//! F1: the fused walk's consumers skip a partition with no visible record. It
//! is neither folded nor filled, and the lightmap, ShadowmaskAtlas, texel-step
//! report and warnings, mover gate rows and stage progress all equal the
//! unskipped path's, cold, warm and on the shadowmask-only pass.
//! See: context/lib/build_pipeline.md §Compiler pipeline (step 12, Fused walk)

use super::layer_memo_tests::{Baked, Run, bake_windowed, hard};
use super::mover_gate_tests::{FIXTURE, bake_in, poses_of, report, rows_text};
use super::warm_diff_tests::{Quad, floor};
use super::*;
use crate::fixture_pipeline::load_fixture;
use crate::lightmap_layer::{ConsumeProbe, ConsumeStep, Consumed};

// The fixture's lights, in file order; each light's source index is its
// position.
const A: usize = 0;
const L: usize = 1;
const X: usize = 2;

/// Room 0 (cell 0): a 12 m floor under a 2 m plate resting 5 mm above it,
/// whose hard shadow steps. Room 1 (cell 1): a 10 m floor 60 m east, under a
/// 12 m lid (cell 2) 1 m above it that overhangs it 1 m all round. Each
/// sits on a bake layer of its own.
fn quads() -> Vec<Quad> {
    vec![
        floor(0.0, 0.0, 12.0, 12.0, 0.0, 0),
        floor(5.0, 5.0, 2.0, 2.0, 0.005, 0),
        floor(61.0, 1.0, 10.0, 10.0, 0.0, 1),
        floor(60.0, 0.0, 12.0, 12.0, 1.0, 2),
    ]
}

/// A, a hard light over room 0's plate; L, a hard light over the lid, which
/// lights the lid and reaches room 1's floor only through it: every record
/// L stores there is occluded; X, below every floor, which lights nothing.
/// Every one is owner-eligible.
fn lights() -> Vec<MapLight> {
    vec![
        hard([6.0, 3.0, 6.0], 12.0),
        hard([66.0, 3.0, 6.0], 12.0),
        hard([36.0, -1.0, 6.0], 40.0),
    ]
}

fn run_in(cache: Option<&StageCache>) -> Run<'_> {
    Run {
        cache,
        selection: &[],
        pool_edge: None,
        penumbra_floor: false,
    }
}

/// A window that skips, or with `consume_invisible` consumes, every
/// partition with no visible record, observed by a fresh probe.
fn skip_window(
    consume_invisible: bool,
    skip_layer_memo_reads: bool,
) -> (PartitionWindow, ConsumeProbe) {
    let probe = ConsumeProbe::default();
    (
        PartitionWindow {
            consume_invisible,
            consume_probe: Some(probe.clone()),
            skip_layer_memo_reads,
            ..PartitionWindow::default()
        },
        probe,
    )
}

/// Every stage progress published its total and completed it.
fn assert_progress_completes(baked: &Baked, case: &str) {
    for (stage, (total, completed)) in [
        ("lightmap", baked.lightmap_progress),
        ("shadowmask", baked.shadowmask_progress),
    ] {
        assert!(completed > 0, "{case}: {stage} progress advanced");
        assert_eq!(total, Some(completed), "{case}: {stage} progress completes");
    }
}

/// Bake `lights` cold, consuming every partition: the reference.
fn unskipped(lights: &[MapLight]) -> Baked {
    let (window, probe) = skip_window(true, false);
    let baked = bake_windowed(&quads(), lights, run_in(None), &window);
    assert!(
        probe.took(ConsumeStep::FoldSkipped).is_empty()
            && probe.took(ConsumeStep::FillSkipped).is_empty(),
        "the reference skips nothing"
    );
    assert_progress_completes(&baked, "unskipped");
    baked
}

/// Remove every ShadowmaskAtlas memo entry holding section `id42`: the
/// base build's and the re-tint's store the same section.
fn remove_shadowmask_memos(dir: &std::path::Path, id42: &[u8]) {
    let mut removed = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        // The cache root also holds directories (baselines, records).
        if path.is_file() && std::fs::read(&path).unwrap().ends_with(id42) {
            std::fs::remove_file(&path).unwrap();
            removed += 1;
        }
    }
    assert!(removed > 0, "a shadowmask memo carries the section");
}

fn at(layer: u32, source: usize) -> impl Fn(&Consumed) -> bool {
    move |consumed| consumed.layer == layer && consumed.source == source
}

// F1: L's partition on room 1's layer holds records, every one occluded. It
// is neither folded nor filled; neither is any empty partition. Room 1's
// layer folds nothing at all, and still closes. Bytes, the texel-step
// report and warnings, and progress equal the unskipped bake's.
#[test]
fn a_partition_with_no_visible_record_is_neither_folded_nor_filled_and_bytes_match() {
    let lights = lights();
    let reference = unskipped(&lights);
    assert!(
        !reference.warnings.is_empty(),
        "room 0's plate steps, so the warnings compare something"
    );
    let (room0, room1, lid) = (
        reference.placements[0].layer,
        reference.placements[2].layer,
        reference.placements[3].layer,
    );
    assert_eq!(reference.layer_count, 3, "one bake layer per cell");
    assert!(room0 != room1 && room1 != lid && room0 != lid);

    let (window, probe) = skip_window(false, false);
    let skipped = bake_windowed(&quads(), &lights, run_in(None), &window);
    skipped.assert_equals(&reference, "cold, skipping");
    assert_progress_completes(&skipped, "cold, skipping");

    let fold_skipped = probe.took(ConsumeStep::FoldSkipped);
    let fill_skipped = probe.took(ConsumeStep::FillSkipped);
    let occluded = fold_skipped
        .iter()
        .find(|consumed| at(room1, L)(consumed))
        .expect("L's occluded partition on room 1's layer is not folded");
    assert!(
        occluded.records > 0,
        "L stores occluded records on room 1's floor: {occluded:?}"
    );
    assert!(fill_skipped.iter().any(at(room1, L)), "nor filled");
    for layer in [room0, room1, lid] {
        assert!(
            fold_skipped.iter().any(at(layer, X)) && fill_skipped.iter().any(at(layer, X)),
            "X's empty partition on layer {layer} is skipped"
        );
    }
    let folded = probe.took(ConsumeStep::Folded);
    let filled = probe.took(ConsumeStep::Filled);
    assert!(
        !folded.iter().any(|consumed| consumed.layer == room1),
        "room 1's layer folds no partition: {folded:?}"
    );
    assert!(folded.iter().any(at(room0, A)) && filled.iter().any(at(room0, A)));
    assert!(folded.iter().any(at(lid, L)) && filled.iter().any(at(lid, L)));
    // Every item still reaches the consumer: each is folded or skipped.
    assert_eq!(
        folded.len() + fold_skipped.len(),
        lights.len() * reference.layer_count as usize
    );
    assert_eq!(
        filled.len() + fill_skipped.len(),
        lights.len() * reference.layer_count as usize
    );
}

// F1, warm: partitions loaded from the cache skip as baked ones do, and the
// shadowmask-only pass after a lightmap hit skips their fill. Each equals
// the unskipped cold bake.
#[test]
fn cached_partitions_with_no_visible_record_skip_and_warm_equals_cold() {
    let dir = super::fresh_cache_dir("consume_skip");
    let cache = StageCache::new(&dir).expect("create consume-skip cache");
    let base = bake_windowed(
        &quads(),
        &lights(),
        run_in(Some(&cache)),
        &PartitionWindow::default(),
    );
    base.assert_equals(&unskipped(&lights()), "base");

    // A re-tint misses the section but keys no partition, so every
    // partition loads; reading no layer memo, every layer folds.
    let mut tinted = lights();
    tinted[A].color = [0.3, 0.9, 0.5];
    let reference = unskipped(&tinted);
    cache.clear_test_accesses();
    let (window, probe) = skip_window(false, true);
    let warm = bake_windowed(&quads(), &tinted, run_in(Some(&cache)), &window);
    warm.assert_equals(&reference, "warm re-tint, skipping");
    assert_progress_completes(&warm, "warm re-tint");
    let partitions = cache.test_access("lightmap_layer");
    assert!(
        partitions.read_hits > 0 && partitions.writes == 0,
        "every partition loads: {partitions:?}"
    );
    let room1 = reference.placements[2].layer;
    let occluded = probe
        .took(ConsumeStep::FoldSkipped)
        .into_iter()
        .find(at(room1, L))
        .expect("L's loaded partition on room 1's layer is not folded");
    assert!(occluded.records > 0);
    assert!(
        probe
            .took(ConsumeStep::FillSkipped)
            .iter()
            .any(at(room1, L))
    );

    // With the ShadowmaskAtlas memo gone, the lightmap section hits and the
    // shadowmask-only pass reads the partitions: it fills nothing invisible.
    remove_shadowmask_memos(&dir, &warm.shadowmask);
    cache.clear_test_accesses();
    let (window, probe) = skip_window(false, true);
    let mask_pass = bake_windowed(&quads(), &tinted, run_in(Some(&cache)), &window);
    assert_eq!(cache.test_access("lightmap_section").read_hits, 1);
    mask_pass.assert_equals(&reference, "shadowmask-only pass, skipping");
    assert_progress_completes(&mask_pass, "shadowmask-only pass");
    assert!(
        probe.took(ConsumeStep::Folded).is_empty()
            && probe.took(ConsumeStep::FoldSkipped).is_empty(),
        "a lightmap hit folds nothing"
    );
    assert!(
        probe
            .took(ConsumeStep::FillSkipped)
            .iter()
            .any(at(room1, L)),
        "L's partition on room 1's layer is not filled"
    );
    let room0 = reference.placements[0].layer;
    assert!(probe.took(ConsumeStep::Filled).iter().any(at(room0, A)));
    drop(cache);
    let _ = std::fs::remove_dir_all(&dir);
}

// F1: the mover light gate still reads every partition the consumers skip:
// its rows and report, and the lightmap's progress, equal the unskipped
// bake's.
#[test]
fn the_mover_gate_reads_skipped_partitions_and_its_rows_match_the_unskipped_bake() {
    let mut fx = load_fixture(FIXTURE);
    // A light under the sealed room's floor slab: every record it stores on
    // the walls and ceiling facing it is occluded.
    let mut under = fx.lights[0].clone();
    under.origin.y = -2.0;
    fx.lights.push(under);
    let poses = poses_of(&fx);
    let (full_window, _) = skip_window(true, false);
    let full = bake_in(&fx, &fx.lights, &poses, &full_window, None);
    let (skipping, probe) = skip_window(false, false);
    let skipped = bake_in(&fx, &fx.lights, &poses, &skipping, None);
    let under = fx.lights.len() - 1;
    assert!(
        probe
            .took(ConsumeStep::FoldSkipped)
            .iter()
            .any(|consumed| consumed.source == under && consumed.records > 0),
        "the light under the floor stores occluded records, and folds none: {:?}",
        probe.took(ConsumeStep::FoldSkipped)
    );
    assert!(full.output.mover_light.as_ref().unwrap().rows().count() > 0);
    assert_eq!(rows_text(&skipped.output), rows_text(&full.output));
    assert_eq!(
        report(&fx, &poses, &skipped.output),
        report(&fx, &poses, &full.output)
    );
    assert!(
        skipped.output.lightmap.section.to_bytes() == full.output.lightmap.section.to_bytes(),
        "lightmap bytes"
    );
    assert_eq!(
        skipped.output.shadowmask.as_ref().map(|s| s.to_bytes()),
        full.output.shadowmask.as_ref().map(|s| s.to_bytes())
    );
    assert_eq!(skipped.lightmap_total, Some(skipped.lightmap_completed));
    assert_eq!(
        (skipped.lightmap_total, skipped.lightmap_completed),
        (full.lightmap_total, full.lightmap_completed)
    );
}
