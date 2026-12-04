// The dense-change backstop through the production pipeline, in process. Under the cache's
// threshold override, at 0 every reach a crate move changes bakes whole (the lightmap
// partitions and SH patch-direct layers of every light that reaches it, and the SH ray
// records), and at 1 every one diffs. At the measured default, moving every pillar of a hall
// bakes its lights whole and repainting a corner stool diffs exactly as before. Every warm build
// equals a `--no-cache` build byte for byte, the Build Summary names exactly the reaches baked
// whole, and a whole-baked light's tiles count fresh as a cold build's do.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::cache::StageCache;
use crate::pipeline::StageId;
use crate::reflection_probes::placement_test_fixtures::{
    box_brush, entity, sealed_room, textured_box_brush,
};
use crate::reporter::{BuildSummary, ProgressCounts, Reporter, StageCost, StageProgress};

/// A sealed room with a crate at map x `crate_x` and two point lights,
/// both reaching the crate.
fn room(crate_x: f64) -> String {
    let mut world = sealed_room([-256.0, -256.0, 0.0], [256.0, 256.0, 192.0]);
    world.push(box_brush(
        [crate_x, -16.0, 0.0],
        [crate_x + 32.0, 16.0, 32.0],
    ));
    let light = |origin: &str| {
        entity(
            "light",
            &format!(
                "\"origin\" \"{origin}\"\n\"light\" \"300\"\n\"_falloff_range\" \"512\"\n\"_light_size\" \"0\""
            ),
            &[],
        )
    };
    [
        entity("worldspawn", "", &world),
        light("-96 -64 128"),
        light("128 96 96"),
    ]
    .join("\n")
        + "\n"
}

/// The reporter a test reads the Build Summary from.
#[derive(Default)]
struct KeepSummary(Mutex<Option<BuildSummary>>);

impl Reporter for KeepSummary {
    fn begin_stage(&self, _: StageId) {}
    fn declare_progress(&self, _: StageId, _: StageProgress) {}
    fn finish_stage(&self, _: StageId) {}
    fn skip_stage(&self, _: StageId) {}
    fn finalize(&self, summary: BuildSummary) {
        *self.0.lock().unwrap() = Some(summary);
    }
    fn finalize_failure(&self) {}
}

/// One in-process build of `map`: over `<root>/cache` with the dense-change
/// threshold at `threshold` (`None`: the default), or with `--no-cache`
/// when `cached` is false. The PRL bytes and the Build Summary.
fn build(root: &Path, map: &Path, cached: bool, threshold: Option<f64>) -> (Vec<u8>, BuildSummary) {
    let path = |name: &str| root.join(name).to_string_lossy().into_owned();
    let out = root.join(if cached { "warm.prl" } else { "cold.prl" });
    let mut argv = vec![
        map.to_string_lossy().into_owned(),
        "--baked-root".to_owned(),
        path("baked"),
        "-o".to_owned(),
        out.to_string_lossy().into_owned(),
        "--sh-probe-spacing".to_owned(),
        "2".to_owned(),
        "--lightmap-density".to_owned(),
        "0.5".to_owned(),
    ];
    if cached {
        argv.extend(["--cache-dir".to_owned(), path("cache")]);
    } else {
        argv.push("--no-cache".to_owned());
    }
    let args = crate::parse_args_from(argv.into_iter()).expect("arguments parse");
    let cache: Option<StageCache> =
        crate::construct_stage_cache(&args).map(|cache| match threshold {
            Some(threshold) => cache.with_dense_change_threshold(threshold),
            None => cache,
        });
    let reporter = Arc::new(KeepSummary::default());
    crate::pipeline::lightmap_stage::with_reach_verify(false, || {
        crate::pipeline::run(
            &args,
            cache,
            Instant::now(),
            reporter.clone(),
            Arc::new(crate::governor::Governor::new(2, false)),
        )
    })
    .expect("the room compiles");
    let summary = reporter.0.lock().unwrap().take().expect("a Build Summary");
    (std::fs::read(&out).expect("read the PRL"), summary)
}

fn cost(summary: &BuildSummary, stage: StageId) -> Option<&StageCost> {
    summary
        .cost_causes
        .stages
        .iter()
        .find(|cost| cost.stage == stage.label())
}

fn lightmap_counts(summary: &BuildSummary) -> ProgressCounts {
    summary
        .counts_of(StageId::LightmapBake.label())
        .expect("the lightmap stage reports counts")
}

/// A map built into a fresh cache, then edited: the edited map, its cold
/// build, and the cache each warm build copies.
struct Edited {
    root: tempfile::TempDir,
    map: std::path::PathBuf,
    cold: Vec<u8>,
    cold_summary: BuildSummary,
}

fn edited(base: &str, edit: &str) -> Edited {
    let root = tempfile::tempdir().unwrap();
    let map = root.path().join("dense.map");
    std::fs::write(&map, base).unwrap();
    build(root.path(), &map, true, None);
    std::fs::write(&map, edit).unwrap();
    let (cold, cold_summary) = build(root.path(), &map, false, None);
    Edited {
        root,
        map,
        cold,
        cold_summary,
    }
}

/// A warm build of the edited room over a copy of the base cache.
fn warm(edited: &Edited, threshold: Option<f64>) -> (Vec<u8>, BuildSummary) {
    let run = tempfile::tempdir().unwrap();
    for dir in ["cache", "baked"] {
        let from = edited.root.path().join(dir);
        if from.exists() {
            copy_dir(&from, &run.path().join(dir));
        }
    }
    build(run.path(), &edited.map, true, threshold)
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// The corner stool's texture before a local edit repaints it.
const STOOL: &str = "test/stool";

/// A wide room with a 4 × 4 grid of pillars, each shifted `shift` u on x,
/// a stool in one corner textured `stool`, and two point lights over the
/// pillars.
fn hall(shift: f64, stool: &str) -> String {
    let mut world = sealed_room([-512.0, -512.0, 0.0], [512.0, 512.0, 192.0]);
    for i in 0..4 {
        for j in 0..4 {
            let (x, y) = (
                -384.0 + 224.0 * f64::from(i) + shift,
                -384.0 + 224.0 * f64::from(j),
            );
            world.push(box_brush([x, y, 0.0], [x + 32.0, y + 32.0, 128.0]));
        }
    }
    world.push(textured_box_brush(
        [440.0, 448.0, 0.0],
        [456.0, 464.0, 16.0],
        stool,
    ));
    let light = |origin: &str| {
        entity(
            "light",
            &format!(
                "\"origin\" \"{origin}\"\n\"light\" \"300\"\n\"_falloff_range\" \"640\"\n\"_light_size\" \"0\""
            ),
            &[],
        )
    };
    [
        entity("worldspawn", "", &world),
        light("-160 -160 160"),
        light("160 160 160"),
    ]
    .join("\n")
        + "\n"
}

// L3b at the measured default, and the local edit's counts unchanged. A
// warm build after every pillar moves bakes both lights whole: the Summary
// names each, with its share past the threshold. A warm build after the
// corner stool is retextured (new triangle ids on a small brush, no split
// moved) bakes nothing whole and re-traces exactly what today's diff does:
// its counts and cost lines equal a warm build at threshold 1. Each equals
// cold.
#[test]
fn the_default_bakes_a_dense_edit_whole_and_a_local_edit_still_diffs() {
    let dense = edited(&hall(0.0, STOOL), &hall(16.0, STOOL));
    let (prl, summary) = warm(&dense, None);
    assert!(prl == dense.cold, "a dense edit's warm build equals cold");
    let lightmap = cost(&summary, StageId::LightmapBake).expect("the lightmap re-traced");
    assert_eq!(lightmap.baked_whole.len(), 2, "{lightmap:?}");
    assert!(
        lightmap.baked_whole.iter().all(|whole| whole.percent > 30),
        "{lightmap:?}"
    );

    let local = edited(&hall(0.0, STOOL), &hall(0.0, "test/stool_painted"));
    let (prl, summary) = warm(&local, None);
    assert!(prl == local.cold, "a local edit's warm build equals cold");
    let (today, today_summary) = warm(&local, Some(1.0));
    assert!(today == local.cold);
    for stage in [StageId::LightmapBake, StageId::ShBake] {
        let (now, then) = (cost(&summary, stage), cost(&today_summary, stage));
        assert_eq!(now, then, "{stage:?} costs as today's diff");
        assert!(now.is_none_or(|cost| cost.baked_whole.is_empty()));
        assert_eq!(
            summary.counts_of(stage.label()),
            today_summary.counts_of(stage.label()),
            "{stage:?} counts as today's diff"
        );
    }
    assert!(
        cost(&summary, StageId::LightmapBake).is_some_and(|cost| cost.samples > 0),
        "the stool sits in a light's reach"
    );
}

// L3b, forced whole and forced diff. At threshold 0 the crate move bakes
// whole every light whose reach it changes, in both re-tracing stages, and
// the SH ray records: the Summary names each under its stage, no unchanged
// light reads as a changed one, and the lightmap's texels all count fresh,
// as cold. At threshold 1 nothing bakes whole and the lightmap re-traces
// fewer texels than cold. Every warm build equals cold.
#[test]
fn forced_thresholds_bake_whole_or_diff_and_both_equal_cold() {
    let edited = edited(&room(-16.0), &room(16.0));
    let names = |cost: &StageCost| -> Vec<String> {
        cost.baked_whole
            .iter()
            .map(|whole| whole.name.clone())
            .collect()
    };

    let (whole, summary) = warm(&edited, Some(0.0));
    assert!(whole == edited.cold, "a whole bake equals cold");
    let lightmap = cost(&summary, StageId::LightmapBake).expect("the lightmap re-traced");
    assert_eq!(names(lightmap).len(), 2, "{lightmap:?}");
    assert!(lightmap.lights.is_empty(), "no light changed: {lightmap:?}");
    assert!(
        lightmap
            .brushes
            .iter()
            .any(|brush| brush.contains("brush 6")),
        "the crate still names the cost: {lightmap:?}"
    );
    let sh = cost(&summary, StageId::ShBake).expect("SH re-traced");
    assert!(
        names(sh).iter().any(|name| name == "SH ray records"),
        "{sh:?}"
    );
    assert_eq!(names(sh).len(), 3, "two layers and the ray records: {sh:?}");
    assert!(sh.lights.is_empty(), "{sh:?}");
    let lines = summary.cost_causes.lines().join("\n");
    assert!(
        lines.contains("% of its lightmap tiles, past the dense-change threshold)")
            && lines.contains("% of reach, past the dense-change threshold)")
            && lines.contains("baked whole: SH ray records (changed set "),
        "{lines}"
    );
    let (warm_counts, cold_counts) = (
        lightmap_counts(&summary),
        lightmap_counts(&edited.cold_summary),
    );
    assert_eq!(
        warm_counts.fresh, cold_counts.fresh,
        "a whole-baked light's tiles count fresh, as cold"
    );

    let (diffed, summary) = warm(&edited, Some(1.0));
    assert!(diffed == edited.cold, "a diff equals cold");
    for stage in [StageId::LightmapBake, StageId::ShBake] {
        if let Some(cost) = cost(&summary, stage) {
            assert!(cost.baked_whole.is_empty(), "{cost:?}");
        }
    }
    assert!(
        lightmap_counts(&summary).fresh < cold_counts.fresh,
        "the diff re-traces less than a whole bake"
    );
}
