// Warm builds under a lowered probe limit (W14, cap half), in process through the production
// pipeline: the placement memo folds the limit, so a lowered limit misses and the default hits
// again; an edit that changes which probes the limit keeps builds warm equal to cold. The
// routine test runs on two water pools in one room, which has no usable id 51, so the level
// cap is the limit; the heavy one on glossy-reflections-test with glossy reflections on, whose
// id 51 is usable, so the per-cell fit under a lowered world-face ceiling is the limit. The
// heavy test is `#[ignore]`d and takes several minutes (eight builds); run it on demand with
// `cargo test -p postretro-level-compiler --bins -- --ignored glossy_map_brush_edit_and_lowered_cap`
// See: context/lib/build_pipeline.md §Build Cache, §Compiler pipeline step 14

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use log::Level;
use postretro_level_format::reflection_probes::{LEVEL_PROBE_CAP, ReflectionProbesSection};
use postretro_test_log_capture::LogCapture;

use super::ClassCeilings;
use super::capture_exclusion_test_fixtures::{pool_between, textured_room};
use super::placement_memo::PLACEMENT_STAGE;
use super::placement_test_fixtures::entity;
use super::section_tap::{arm_section_tap, take_section_tap};
use crate::cache::StageCache;

/// What bounds placement in a build: the level cap where id 51 is not
/// usable, the class ceilings where it is.
#[derive(Debug, Clone, Copy)]
struct Limit {
    cap: usize,
    ceilings: ClassCeilings,
}

impl Limit {
    const DEFAULT: Self = Self {
        cap: LEVEL_PROBE_CAP,
        ceilings: ClassCeilings::PRODUCTION,
    };

    fn cap(cap: usize) -> Self {
        Self {
            cap,
            ..Self::DEFAULT
        }
    }

    fn world_ceiling(world: usize) -> Self {
        Self {
            ceilings: ClassCeilings {
                world,
                ..ClassCeilings::PRODUCTION
            },
            ..Self::DEFAULT
        }
    }
}

/// One in-process build of `map` (already written) under `limit`: warm
/// over `<root>/cache` when `cached`, else `--no-cache`. The PRL bytes, the
/// cache it used and the probe stage's section.
fn build(
    root: &Path,
    map: &Path,
    cached: bool,
    limit: Limit,
    extra: &[&str],
    workers: usize,
) -> (Vec<u8>, Option<StageCache>, Option<ReflectionProbesSection>) {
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
    args.reflection_probe_cap = limit.cap;
    args.reflection_probe_ceilings = limit.ceilings;
    let cache = crate::construct_stage_cache(&args);
    let reporter: Arc<dyn crate::reporter::Reporter> = Arc::new(
        crate::reporter::PlainReporter::new(Instant::now(), crate::logger::LogSink::default()),
    );
    arm_section_tap();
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
    let section = take_section_tap()
        .expect("the build reached the probe stage")
        .map(|tapped| {
            ReflectionProbesSection::from_bytes(&tapped.bytes).expect("the stage's section decodes")
        });
    (std::fs::read(&out).expect("read the PRL"), cache, section)
}

fn placement_use(cache: &StageCache) -> (usize, usize) {
    let access = cache.test_access(PLACEMENT_STAGE);
    (access.read_hits, access.writes)
}

/// The drop warnings logged since `logs` started or was cleared whose
/// message holds `marker`: the level cap's or the per-cell fit's.
fn drops(logs: &LogCapture, marker: &str) -> Vec<String> {
    logs.records()
        .into_iter()
        .filter(|record| record.level == Level::Warn && record.message.contains(marker))
        .map(|record| record.message)
        .collect()
}

/// The level cap's drop warnings.
fn cap_drops(logs: &LogCapture) -> Vec<String> {
    drops(logs, "-probe cap")
}

/// The per-cell fit's drop warnings.
fn fit_drops(logs: &LogCapture) -> Vec<String> {
    drops(logs, "fit set fits the")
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

// W14, cap half, routine, on a level without a usable id 51. The placement
// memo folds the cap: a build under a cap of one misses the default cap's
// entry, and the default hits again. Under that cap an edit that shrinks the
// west pool moves the cap's choice to the east pool's probe; the warm build
// equals cold at every step, and the section keeps an empty relation.
#[test]
fn a_lowered_cap_rekeys_placement_and_an_edit_moving_its_choice_equals_cold() {
    let root = tempfile::tempdir().unwrap();
    let map = root.path().join("cap.map");
    let logs = LogCapture::start();
    let step = |text: &str, cap: usize| -> (StageCache, Vec<String>) {
        std::fs::write(&map, text).unwrap();
        logs.clear();
        let (warm, cache, section) = build(root.path(), &map, true, Limit::cap(cap), &[], 1);
        let drops = cap_drops(&logs);
        let (cold, _, _) = build(root.path(), &map, false, Limit::cap(cap), &[], 1);
        assert!(warm == cold, "warm equals cold under a cap of {cap}");
        let section = section.expect("the pools keep probes");
        assert!(
            section.relation.is_empty(),
            "no usable id 51: the level cap"
        );
        (cache.expect("a cache"), drops)
    };

    let (cache, drops) = step(&pools(-96.0), LEVEL_PROBE_CAP);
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

    let (cache, _) = step(&pools(-64.0), LEVEL_PROBE_CAP);
    assert_eq!(placement_use(&cache), (0, 1), "the default cap re-places");
    let (cache, _) = step(&pools(-64.0), LEVEL_PROBE_CAP);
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
/// y 480–512), against the glossy north wall: a brush edit in front of a
/// glossy wall. It was meant to shrink the floor strip's bound area below
/// the ceiling strip's, moving which probe a lowered limit drops; on the
/// current map it does not (both the base and the step drop glossy world
/// face 52's probe, under the old cap and under the fit alike), so the test
/// no longer claims it.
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
// on, the default. Its id 51 is usable, so the per-cell fit is the limit: under a world
// ceiling one below the base's world bound, the worst camera cell, whose
// world set holds every probe, drops the smallest world-only probe. Over
// one cache: the base at the default ceilings, then the step (a brush edit
// in front of a glossy wall, [`STEP`]), then the base and the step under
// the lowered ceiling. Each warm build equals cold.
#[test]
#[ignore = "heavy, several minutes; see the file header for the run command"]
fn glossy_map_brush_edit_and_lowered_cap_build_warm_equal_to_cold() {
    let root = tempfile::tempdir().unwrap();
    let map = scratch_content(root.path(), "glossy-reflections-test");
    let base = std::fs::read_to_string(&map).unwrap();
    let stepped = with_step(&base);
    let logs = LogCapture::start();
    // Glossy reflections are on by default.
    let glossy: [&str; 0] = [];
    let run = |case: &str, text: &str, limit: Limit| {
        std::fs::write(&map, text).unwrap();
        let started = Instant::now();
        logs.clear();
        let (warm, _, section) = build(root.path(), &map, true, limit, &glossy, 6);
        let fit = fit_drops(&logs);
        assert!(
            cap_drops(&logs).is_empty(),
            "{case}: the level cap never acts"
        );
        let warm_s = started.elapsed().as_secs_f32();
        let (cold, _, _) = build(root.path(), &map, false, limit, &glossy, 6);
        println!(
            "{case}: warm {warm_s:.1} s, cold {:.1} s",
            started.elapsed().as_secs_f32() - warm_s
        );
        assert!(warm == cold, "{case}: warm equals cold");
        let section = section.expect("the map keeps probes");
        assert!(!section.relation.is_empty(), "{case}: a usable id 51");
        (fit, section)
    };
    let (base_drops, base_section) = run("base", &base, Limit::DEFAULT);
    let (step_drops, _) = run("step before the glossy wall", &stepped, Limit::DEFAULT);
    assert!(
        base_drops.is_empty() && step_drops.is_empty(),
        "{base_drops:?} {step_drops:?}"
    );
    let bound = base_section.world_pool_bound as usize;
    println!(
        "base: {} probe(s), world bound {bound}, water bound {}",
        base_section.probes.len(),
        base_section.water_pool_bound
    );
    assert!(
        bound > 1,
        "the base's worst world fit set holds several probes"
    );
    let lowered = Limit::world_ceiling(bound - 1);
    let (base_lowered, _) = run("base under the lowered ceiling", &base, lowered);
    let (step_lowered, _) = run("step under the lowered ceiling", &stepped, lowered);
    println!("base lowered: {base_lowered:?}\nstep lowered: {step_lowered:?}");
    assert_eq!(
        base_lowered.len(),
        1,
        "the lowered ceiling drops world probes: {base_lowered:?}"
    );
    assert_eq!(step_lowered.len(), 1, "{step_lowered:?}");
}
