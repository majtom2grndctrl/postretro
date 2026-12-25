//! Chains of warm builds through the binary over the warm-equals-cold fixture family: two
//! edits built in turn (W15, RW-1) or together (W16, RW-14), two worktrees of one map on
//! one cache (W17, RW-16), a revert with and without an eviction between (F8, RW-4), and
//! two maps interleaved on one cache (F9). Every build equals its cold build byte for byte.
//! Re-trace counts come from the Build Summary's cost causes in the summary telemetry. The
//! two edits sit in different sealed rooms, so no ray or texel reaches both and their
//! re-trace sets are disjoint: the union's count is the sum.
//! See: context/lib/build_pipeline.md §Build Cache (Local-edit locality, Eviction)

mod prl_build_support;
mod warm_matrix_support;

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use warm_matrix_support::{
    Brush, Built, Cache, Cost, Scene, WALL, assert_costs_no_more_than_a_no_op, assert_same_prl,
    build_at, build_named, cache_files, cold_reference, copied, seeded, seeded_at,
    warm_equals_cold, warm_equals_cold_at,
};

/// One edit to the base scene.
type Edit = fn(&mut Scene);

/// Edit X: room A's crate moved.
fn edit_x(scene: &mut Scene) {
    scene.crate_at[1] += 32;
}

/// Edit Y: room B's linked table's top thickened and re-cloned, which moves
/// no BSP split. Raising the top instead moves one under the order-free
/// splitter, and the two edits' re-trace sets then overlapped (W16's SH
/// rays fell 47 short of the sum), so the exact counts below would no
/// longer hold.
fn edit_y(scene: &mut Scene) {
    scene.table.content.brushes[0] = Brush::cuboid([-48, -32, 40], [48, 32, 52], WALL);
    scene.table = scene.table.clone().recloned();
}

fn scene(edits: &[Edit]) -> Scene {
    let mut scene = Scene::default();
    for edit in edits {
        edit(&mut scene);
    }
    scene
}

/// Per re-tracing stage, (samples, rays) re-traced.
fn work(built: &Built) -> BTreeMap<String, (u64, u64)> {
    built
        .costs()
        .into_iter()
        .map(|(stage, Cost { samples, rays, .. })| (stage, (samples, rays.unwrap_or(0))))
        .collect()
}

fn sum(
    a: &BTreeMap<String, (u64, u64)>,
    b: &BTreeMap<String, (u64, u64)>,
) -> BTreeMap<String, (u64, u64)> {
    let mut out = a.clone();
    for (stage, (samples, rays)) in b {
        let entry = out.entry(stage.clone()).or_default();
        entry.0 += samples;
        entry.1 += rays;
    }
    out
}

/// `edits` built warm over a copy of `base` against cold; the warm build.
fn from_base(case: &str, base: &Path, edits: &[Edit]) -> Built {
    let state = copied(base);
    warm_equals_cold(case, &scene(edits), state.path(), Some(base))
}

// W15 (RW-1) and W16 (RW-14). Over one base cache: X alone, Y alone, and
// X and Y together each equal cold, and X then Y built in turn equal cold.
// The second chained build re-traces exactly what Y alone re-traces from
// the base, per stage, samples and rays alike: its own edit's work, not
// X's again. Both edits in one build re-trace exactly the sum of each
// alone in SH rays (the rooms are sealed apart, so the two re-trace sets
// are disjoint), and between the larger and the sum in SH samples: the
// sun's patch-direct segments are long enough that a sample can cross both
// edits, and a sample counts once in the union. Lightmap texels sum exactly
// while every light diffs. A light past the dense-change threshold in
// either edit alone bakes whole together too (the changed set only grows),
// and a whole bake re-traces the other edit's texels in that light once,
// so the texels then lie between the larger and the sum.
#[test]
fn w15_w16_chained_and_combined_edits_retrace_their_own_work() {
    let base = seeded(&Scene::default());
    let x_built = from_base("X alone", base.path(), &[edit_x]);
    let y_built = from_base("Y alone", base.path(), &[edit_y]);
    let (x, y) = (work(&x_built), work(&y_built));
    assert!(
        !x.is_empty() && !y.is_empty(),
        "both edits re-trace: {x:?} {y:?}"
    );
    let both_built = from_base("X and Y together", base.path(), &[edit_x, edit_y]);
    let both = work(&both_built);
    let whole = |built: &Built| -> BTreeSet<String> {
        built
            .costs()
            .get("Lightmap Bake")
            .map(|cost| cost.baked_whole.iter().cloned().collect())
            .unwrap_or_default()
    };
    let whole_alone: BTreeSet<String> = whole(&x_built).union(&whole(&y_built)).cloned().collect();
    assert!(
        whole_alone.is_subset(&whole(&both_built)),
        "a light baked whole for either edit bakes whole for both: {whole_alone:?}"
    );
    let summed = sum(&x, &y);
    assert_eq!(
        both.keys().collect::<Vec<_>>(),
        summed.keys().collect::<Vec<_>>()
    );
    for (stage, &(samples, rays)) in &both {
        let (max_samples, max_rays) = summed[stage];
        let larger = x
            .get(stage)
            .map_or(0, |w| w.0)
            .max(y.get(stage).map_or(0, |w| w.0));
        assert_eq!(
            rays, max_rays,
            "W16: {stage} rays are the union of disjoint sets"
        );
        if stage == "Lightmap Bake" && whole(&both_built).is_empty() {
            assert_eq!(samples, max_samples, "W16: lightmap texels are disjoint");
        }
        assert!(
            (larger..=max_samples).contains(&samples),
            "W16: {stage} samples {samples} within the union's bounds {larger}..={max_samples}"
        );
    }

    let state = copied(base.path());
    warm_equals_cold(
        "X first",
        &scene(&[edit_x]),
        state.path(),
        Some(base.path()),
    );
    let before = copied(state.path());
    let second = warm_equals_cold(
        "then Y",
        &scene(&[edit_x, edit_y]),
        state.path(),
        Some(before.path()),
    );
    assert_eq!(
        work(&second),
        y,
        "W15: the second build re-traces Y's work alone"
    );
}

// W17 (RW-16). Two worktrees of one map, one with X and one with Y, built
// alternately on one cache: each build equals its cold build and
// re-traces at most the union of both edits' re-trace sets and direct
// diffs, per stage. A build diffs against the other worktree's build, so
// it reverts that edit as well as applying its own: the bound takes each
// edit's set applied to the base and reverted from the edited build. The
// base-applied sets alone undercount, since reverting X reads the segments
// X's build recorded: Y after X re-traced 217,609 SH rays against 216,585
// for X and Y from the base (measured 2026-11-30 at 1 m probe spacing and
// 0.25 m lightmap density; the suite now builds coarser).
#[test]
fn w17_two_worktrees_alternating_on_one_cache() {
    let base = seeded(&Scene::default());
    let x = work(&from_base("X alone", base.path(), &[edit_x]));
    let y = work(&from_base("Y alone", base.path(), &[edit_y]));
    // Each edit's set in both directions: applied to the base, and
    // reverted from a cache that holds only the edited build (the build
    // after the other worktree's diffs against those recorded segments).
    let reverted = |edit: Edit| {
        let edited = seeded(&scene(&[edit]));
        work(&warm_equals_cold(
            "reverted",
            &Scene::default(),
            edited.path(),
            None,
        ))
    };
    let bound = sum(&sum(&x, &y), &sum(&reverted(edit_x), &reverted(edit_y)));

    let state = copied(base.path());
    let (one, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let steps: [(&Path, Edit); 4] = [
        (one.path(), edit_x),
        (two.path(), edit_y),
        (one.path(), edit_x),
        (two.path(), edit_y),
    ];
    for (step, (worktree, edit)) in steps.into_iter().enumerate() {
        let scene = scene(&[edit]);
        let before = copied(state.path());
        let warm = build_at(&scene, Cache::Warm(state.path()), &[], Some(worktree));
        let case = format!("W17 step {step}");
        assert_same_prl(
            &case,
            &scene,
            &warm,
            &cold_reference(&scene),
            Some(before.path()),
        );
        for (stage, (samples, rays)) in work(&warm) {
            let (max_samples, max_rays) = bound.get(&stage).copied().unwrap_or_default();
            assert!(
                samples <= max_samples && rays <= max_rays,
                "{case}: {stage} re-traced {samples} samples and {rays} rays, past the \
                 union's {max_samples} and {max_rays}"
            );
        }
    }
}

/// Build another map, from its own lasting content root `worktree`, at a
/// budget of one byte: its start-of-build sweep evicts every entry no map's
/// newest build references and every ray-record chunk.
fn evict_by_another_map(state: &Path, worktree: &Path) {
    build_named(
        &scene(&[edit_y]),
        Cache::Warm(state),
        &["--cache-max-size", "1"],
        Some(worktree),
        "another-map.map",
    );
}

// F8 (RW-4). Reverting an edit with no eviction between the builds hits
// every entry it hit before: nothing re-traces and nothing computes fresh a
// no-op would not. With an eviction between (another map's build at a
// one-byte budget, which takes the base build's entries the edit's build
// left unreferenced, and every ray-record chunk), the revert re-bakes only
// what was evicted: exactly the work of the same revert over a cache that
// only ever held the edit's build, swept the same way, and its Build
// Summary names the eviction. Each build equals cold. Every map keeps one
// content root across its builds: the sweep tells a map's newest build by
// its path.
#[test]
fn f8_a_revert_hits_everything_or_rebakes_only_what_was_evicted() {
    let (map_a, map_b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let base = seeded_at(&Scene::default(), Some(map_a.path()));
    let no_op = build_at(
        &Scene::default(),
        Cache::Warm(copied(base.path()).path()),
        &[],
        Some(map_a.path()),
    );

    let state = copied(base.path());
    let at = Some(map_a.path());
    warm_equals_cold_at(
        "edit",
        &scene(&[edit_x]),
        state.path(),
        Some(base.path()),
        at,
    );
    let evicted = copied(state.path());
    let before = copied(state.path());
    let revert = warm_equals_cold_at(
        "revert",
        &Scene::default(),
        state.path(),
        Some(before.path()),
        at,
    );
    assert_costs_no_more_than_a_no_op("revert", &revert, &no_op);

    evict_by_another_map(evicted.path(), map_b.path());
    let before = copied(evicted.path());
    let after_eviction = warm_equals_cold_at(
        "revert after eviction",
        &Scene::default(),
        evicted.path(),
        Some(before.path()),
        at,
    );
    let (map_c, map_d) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let reference = seeded_at(&scene(&[edit_x]), Some(map_c.path()));
    evict_by_another_map(reference.path(), map_d.path());
    let expected = build_at(
        &Scene::default(),
        Cache::Warm(reference.path()),
        &[],
        Some(map_c.path()),
    );
    assert!(!work(&after_eviction).is_empty(), "the eviction costs work");
    assert_eq!(
        work(&after_eviction),
        work(&expected),
        "the revert re-bakes only what the eviction took"
    );
    for built in [&after_eviction, &expected] {
        assert!(
            built
                .summary_text()
                .contains("SH traced whole because the cache sweep evicted this map's ray records"),
            "{}",
            built.summary_text()
        );
    }
}

/// Every content-named file under the cache at `state`: stage entries and
/// ray-record chunks, by relative path, with their digests.
fn content_files(state: &Path) -> BTreeMap<std::path::PathBuf, [u8; 32]> {
    cache_files(state)
        .into_iter()
        .filter(|(path, _)| {
            let name = path.file_name().unwrap().to_string_lossy();
            let parent = path.parent().map(|p| p.to_string_lossy().into_owned());
            name.len() == 64
                && name.chars().all(|c| c.is_ascii_hexdigit())
                && matches!(parent.as_deref(), Some("") | Some("ray-records/chunks"))
        })
        .collect()
}

// F9. Two maps' builds interleaved in one cache (base, base, edit, edit,
// revert) each equal their cold builds, and no build overwrites or removes
// an entry or chunk the other map's builds hold: every content-named file
// present before a build is present after it with the same bytes. Equal
// entries may be shared.
#[test]
fn f9_two_maps_interleaved_in_one_cache() {
    let state = tempfile::tempdir().expect("state");
    let other = |edit: bool| {
        let mut scene = Scene::default();
        scene.lights[1].colour = "200 220 255";
        if edit {
            scene.room_b_east = 384;
        }
        scene
    };
    let steps: Vec<(&str, &str, Scene)> = vec![
        ("A base", "map-a.map", Scene::default()),
        ("B base", "map-b.map", other(false)),
        ("A edit", "map-a.map", scene(&[edit_x])),
        ("B edit", "map-b.map", other(true)),
        ("A revert", "map-a.map", Scene::default()),
    ];
    for (case, name, scene) in steps {
        let held = content_files(state.path());
        let before = copied(state.path());
        let warm = build_named(&scene, Cache::Warm(state.path()), &[], None, name);
        let _ = before;
        assert_same_prl(case, &scene, &warm, &cold_reference(&scene), None);
        let after = content_files(state.path());
        for (path, digest) in &held {
            assert_eq!(
                after.get(path),
                Some(digest),
                "{case}: {} was overwritten or removed",
                path.display()
            );
        }
    }
}
