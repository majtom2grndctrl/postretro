// Warm builds under a lowered reflection-probe cap (W14, cap half), in process through the
// production pipeline: the placement memo folds the cap, so a lowered cap misses and the
// default hits again; an edit that changes which probes the cap keeps builds warm equal to
// cold. The routine test runs on two water pools; the heavy one on glossy-reflections-test
// with glossy reflections on. The heavy test is `#[ignore]`d and takes several minutes (eight
// builds); run it on demand with
// `cargo test -p postretro-level-compiler --bins -- --ignored glossy_map_brush_edit_and_lowered_cap`
// See: context/lib/build_pipeline.md §Build Cache, §Compiler pipeline step 14

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use log::Level;
use postretro_level_format::reflection_probes::MAX_REFLECTION_PROBES;
use postretro_test_log_capture::LogCapture;

use super::capture_exclusion_test_fixtures::{pool_between, textured_room};
use super::placement_memo::PLACEMENT_STAGE;
use super::placement_test_fixtures::entity;
use crate::cache::StageCache;

/// One in-process build of `map` (already written) under `cap`: warm over
/// `<root>/cache` when `cached`, else `--no-cache`. The PRL bytes and the
/// cache it used.
fn build(
    root: &Path,
    map: &Path,
    cached: bool,
    cap: usize,
    extra: &[&str],
    workers: usize,
) -> (Vec<u8>, Option<StageCache>) {
    let path = |name: &str| root.join(name).to_string_lossy().into_owned();
    let out = root.join(if cached { "warm.prl" } else { "cold.prl" });
    let mut argv = vec![
        map.to_string_lossy().into_owned(),
        "--baked-root".to_owned(),
        path("baked"),
        "-o".to_owned(),
        out.to_string_lossy().into_owned(),
    ];
    if cached {
        argv.extend(["--cache-dir".to_owned(), path("cache")]);
    } else {
        argv.push("--no-cache".to_owned());
    }
    argv.extend(extra.iter().map(|arg| (*arg).to_owned()));
    let mut args = crate::parse_args_from(argv.into_iter()).expect("arguments parse");
    args.reflection_probe_cap = cap;
    let cache = crate::construct_stage_cache(&args);
    let reporter: Arc<dyn crate::reporter::Reporter> = Arc::new(
        crate::reporter::PlainReporter::new(Instant::now(), crate::logger::LogSink::default()),
    );
    crate::pipeline::lightmap_stage::with_reach_verify(false, || {
        crate::pipeline::run(
            &args,
            cache.clone(),
            Instant::now(),
            reporter,
            Arc::new(crate::governor::Governor::new(workers, false)),
        )
    })
    .expect("the map compiles");
    (std::fs::read(&out).expect("read the PRL"), cache)
}

fn placement_use(cache: &StageCache) -> (usize, usize) {
    let access = cache.test_access(PLACEMENT_STAGE);
    (access.read_hits, access.writes)
}

/// The cap's drop warnings logged since `logs` started or was cleared.
fn cap_drops(logs: &LogCapture) -> Vec<String> {
    logs.records()
        .into_iter()
        .filter(|record| record.level == Level::Warn && record.message.contains("-probe cap"))
        .map(|record| record.message)
        .collect()
}

/// Two pools, west from map x `west_near` to −16 and east from 16 to 96,
/// with a light over them. At −96 they bind equal areas and the cap keeps
/// the west one (ties go to the earlier probe); nearer, the east one is the
/// larger.
fn pools(west_near: f64) -> String {
    let mut all = vec![entity("worldspawn", "", &textured_room())];
    all.extend([
        pool_between(west_near, -16.0),
        pool_between(16.0, 96.0),
        entity(
            "light",
            "\"origin\" \"0 96 112\"\n\"light\" \"300\"\n\"_falloff_range\" \"256\"\n\"_light_size\" \"0\"",
            &[],
        ),
    ]);
    all.join("\n") + "\n"
}

// W14, cap half, routine. The placement memo folds the cap: a build under a
// cap of one misses the default cap's entry, and the default hits again.
// Under that cap an edit that shrinks the west pool moves the cap's choice
// to the east pool's probe; the warm build equals cold at every step.
#[test]
fn a_lowered_cap_rekeys_placement_and_an_edit_moving_its_choice_equals_cold() {
    let root = tempfile::tempdir().unwrap();
    let map = root.path().join("cap.map");
    let logs = LogCapture::start();
    let step = |text: &str, cap: usize| -> (StageCache, Vec<String>) {
        std::fs::write(&map, text).unwrap();
        logs.clear();
        let (warm, cache) = build(root.path(), &map, true, cap, &[], 1);
        let drops = cap_drops(&logs);
        let (cold, _) = build(root.path(), &map, false, cap, &[], 1);
        assert!(warm == cold, "warm equals cold under a cap of {cap}");
        (cache.expect("a cache"), drops)
    };

    let (cache, drops) = step(&pools(-96.0), MAX_REFLECTION_PROBES);
    assert_eq!(placement_use(&cache), (0, 1), "the default cap places");
    assert!(drops.is_empty(), "{drops:?}");

    let (cache, kept_west) = step(&pools(-96.0), 1);
    assert_eq!(placement_use(&cache), (0, 1), "a lowered cap misses");
    assert_eq!(kept_west.len(), 1, "{kept_west:?}");

    let (cache, kept_east) = step(&pools(-64.0), 1);
    assert_eq!(placement_use(&cache), (0, 1), "the edit misses");
    assert_eq!(kept_east.len(), 1, "{kept_east:?}");
    assert_ne!(
        kept_west, kept_east,
        "the edit changes which probe the cap keeps"
    );

    let (cache, _) = step(&pools(-64.0), MAX_REFLECTION_PROBES);
    assert_eq!(placement_use(&cache), (0, 1), "the default cap re-places");
    let (cache, _) = step(&pools(-64.0), MAX_REFLECTION_PROBES);
    assert_eq!(placement_use(&cache), (1, 0), "and then hits");
}

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A content root under `root` holding a copy of `map`, every other
/// `content/dev` entry linked beside `maps/`.
fn scratch_content(root: &Path, map: &str) -> PathBuf {
    let maps = root.join("content/maps");
    std::fs::create_dir_all(&maps).unwrap();
    for entry in std::fs::read_dir(workspace().join("content/dev")).unwrap() {
        let entry = entry.unwrap();
        if entry.file_name() != "maps" {
            #[cfg(unix)]
            std::os::unix::fs::symlink(entry.path(), root.join("content").join(entry.file_name()))
                .unwrap();
        }
    }
    let copy = maps.join(format!("{map}.map"));
    std::fs::copy(
        workspace().join(format!("content/dev/maps/{map}.map")),
        &copy,
    )
    .unwrap();
    copy
}

/// A 16 u step across the floor strip north of the pillar (x 384–416,
/// y 480–512), against the glossy north wall: the strip's bound area falls
/// below the ceiling strip's, so the cap drops the floor strip's probe
/// where it dropped the ceiling strip's.
const STEP: &str = "{\n\
( 384 480 0 ) ( 384 481 0 ) ( 384 480 1 ) 50-free-textures/concrete_stone_021 [ 0 1 0 0 ] [ 0 0 -1 0 ] 0 1 1\n\
( 416 480 0 ) ( 416 480 1 ) ( 416 481 0 ) 50-free-textures/concrete_stone_021 [ 0 1 0 0 ] [ 0 0 -1 0 ] 0 1 1\n\
( 384 480 0 ) ( 384 480 1 ) ( 385 480 0 ) 50-free-textures/concrete_stone_021 [ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1\n\
( 384 512 0 ) ( 385 512 0 ) ( 384 512 1 ) 50-free-textures/concrete_stone_021 [ 1 0 0 0 ] [ 0 0 -1 0 ] 0 1 1\n\
( 384 480 0 ) ( 385 480 0 ) ( 384 481 0 ) 50-free-textures/concrete_stone_021 [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1\n\
( 384 480 16 ) ( 384 481 16 ) ( 385 480 16 ) 50-free-textures/concrete_stone_021 [ 1 0 0 0 ] [ 0 -1 0 0 ] 0 1 1\n\
}";

/// The map text with [`STEP`] added as worldspawn's last brush.
fn with_step(text: &str) -> String {
    let end = text
        .find("\n}\n// entity 1")
        .expect("worldspawn ends before entity 1");
    format!("{}\n{STEP}{}", &text[..end], &text[end..])
}

// W14, both halves, heavy: glossy-reflections-test with glossy reflections
// on. Its ten probes under a cap of nine drop one; a step before the glossy
// north wall changes which. Over one cache: the base at the default cap,
// then the step (a brush edit in front of a glossy wall), then the base and
// the step under the lowered cap. Each warm build equals cold.
#[test]
#[ignore = "heavy, several minutes; see the file header for the run command"]
fn glossy_map_brush_edit_and_lowered_cap_build_warm_equal_to_cold() {
    let root = tempfile::tempdir().unwrap();
    let map = scratch_content(root.path(), "glossy-reflections-test");
    let base = std::fs::read_to_string(&map).unwrap();
    let stepped = with_step(&base);
    let logs = LogCapture::start();
    let glossy = ["--glossy-reflections"];
    let mut drops = Vec::new();
    for (case, text, cap) in [
        ("base", &base, MAX_REFLECTION_PROBES),
        (
            "step before the glossy wall",
            &stepped,
            MAX_REFLECTION_PROBES,
        ),
        ("base under a cap of nine", &base, 9),
        ("step under a cap of nine", &stepped, 9),
    ] {
        std::fs::write(&map, text).unwrap();
        let started = Instant::now();
        logs.clear();
        let (warm, _) = build(root.path(), &map, true, cap, &glossy, 6);
        drops.push(cap_drops(&logs));
        let warm_s = started.elapsed().as_secs_f32();
        let (cold, _) = build(root.path(), &map, false, cap, &glossy, 6);
        println!(
            "{case}: warm {warm_s:.1} s, cold {:.1} s",
            started.elapsed().as_secs_f32() - warm_s
        );
        assert!(warm == cold, "{case}: warm equals cold");
    }
    assert!(drops[0].is_empty() && drops[1].is_empty(), "{drops:?}");
    assert_eq!(drops[2].len(), 1, "a cap of nine drops a probe: {drops:?}");
    assert_eq!(drops[3].len(), 1, "{drops:?}");
    assert_ne!(
        drops[2], drops[3],
        "the step changes which probe the cap keeps"
    );
}
