// Reflection probes past the old level cap, heavy (bake optimisation AC 30; streaming AC 1): the glossy routine fixture has a usable id 51, so the per-cell fit at the production ceilings and reflection distance keeps all 532 probes, and its id 54 is byte-identical at one worker and at four.
// In process through the production pipeline, the stage's output tapped before pack writes it. `#[ignore]`d; run on demand with
// `nice -n 10 cargo test -p postretro-level-compiler --bin prl-build -j 6 -- --ignored jobs_determinism_over_cap --nocapture`
// See: context/lib/build_pipeline.md §Compiler pipeline step 14 · resource_management.md §5

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use postretro_level_format::reflection_probes::{LEVEL_PROBE_CAP, ReflectionProbesSection};

use super::placement_memo::PLACEMENT_STAGE;
use super::section_tap::{TappedSection, arm_section_tap, take_section_tap};
use crate::cache::{ProbePart, StageCache};

/// The glossy routine fixture: placement derives 532 world probes, which the
/// old level cap cut to 256.
const MAP: &str = "stress-warren-mini-glossy";
/// Every probe placement derives: at 24 m no camera cell's world fit set
/// passes the world-face ceiling, so the fit drops none (plan, Census).
const PLACED: usize = 532;
/// The fixture's worst world fit set at 24 m and maximum lead (cell 20).
const WORLD_BOUND: u32 = 88;
/// The first build's workers: it bakes every stage cold, and the owner's
/// machine runs heavy work at six.
const WARMING_WORKERS: usize = 6;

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

/// One in-process build of `map` over `<root>/cache` at `workers`: the
/// probe stage's section as it returned it, and the cache it used.
fn build(root: &Path, map: &Path, workers: usize) -> (TappedSection, StageCache) {
    let path = |name: &str| root.join(name).to_string_lossy().into_owned();
    let argv = vec![
        map.to_string_lossy().into_owned(),
        "--baked-root".to_owned(),
        path("baked"),
        "-o".to_owned(),
        path("out.prl"),
        "--cache-dir".to_owned(),
        path("cache"),
        "--glossy-reflections".to_owned(),
        "--jobs".to_owned(),
        workers.to_string(),
    ];
    let args = crate::parse_args_from(argv.into_iter()).expect("arguments parse");
    let cache = crate::construct_stage_cache(&args).expect("a cache directory is named");
    let reporter: Arc<dyn crate::reporter::Reporter> = Arc::new(
        crate::reporter::PlainReporter::new(Instant::now(), crate::logger::LogSink::default()),
    );
    arm_section_tap();
    let result = crate::pipeline::lightmap_stage::with_reach_verify(false, || {
        crate::pipeline::run(
            &args,
            Some(cache.clone()),
            Instant::now(),
            reporter,
            Arc::new(crate::governor::Governor::new(workers, false)),
        )
    });
    let section = take_section_tap()
        .expect("the build reached the probe stage")
        .expect("the map places probes");
    if let Err(error) = result {
        panic!("the build failed: {error:#}");
    }
    (section, cache)
}

/// Remove every probe part and the placement memo, so the next build
/// places and captures every probe fresh while every other stage hits.
fn forget_probes(root: &Path, warmed: &StageCache) {
    let cache = root.join("cache");
    std::fs::remove_dir_all(cache.join("reflection-probes")).expect("the probe parts exist");
    let memos = warmed.test_written_entries(PLACEMENT_STAGE);
    assert!(
        !memos.is_empty(),
        "the warming build wrote its placement memo"
    );
    for memo in memos {
        std::fs::remove_file(cache.join(memo)).expect("remove the placement memo");
    }
}

/// Assert `cache`'s build placed and captured every probe fresh.
fn assert_fresh(cache: &StageCache, workers: usize) {
    let placement = cache.test_access(PLACEMENT_STAGE);
    assert_eq!(
        (placement.read_hits, placement.writes),
        (0, 1),
        "{workers} worker(s): placement ran fresh"
    );
    assert_eq!(
        cache.probe_part_tally(ProbePart::Entry).read_bytes,
        0,
        "{workers} worker(s): no probe entry served"
    );
}

#[test]
#[ignore = "heavy, about half an hour (a cold build of a stress map, then its probe stage twice); see the file header for the run command"]
fn jobs_determinism_over_cap() {
    let root = tempfile::tempdir().unwrap();
    let map = scratch_content(root.path(), MAP);

    let started = Instant::now();
    let (warmed_section, warmed) = build(root.path(), &map, WARMING_WORKERS);
    let warm_s = started.elapsed().as_secs_f32();
    const { assert!(PLACED > LEVEL_PROBE_CAP) };
    assert_eq!(
        warmed_section.probes, PLACED,
        "{MAP}: the fit keeps every probe placement derives"
    );
    let decoded = ReflectionProbesSection::from_bytes(&warmed_section.bytes)
        .expect("a section past the old level cap decodes");
    assert!(
        !decoded.relation.is_empty(),
        "a usable id 51 bakes the relation"
    );
    assert_eq!(
        (decoded.water_pool_bound, decoded.world_pool_bound),
        (0, WORLD_BOUND),
        "the world bound is the census's worst world fit set at 24 m"
    );

    let mut sections = Vec::new();
    for workers in [1, 4] {
        forget_probes(root.path(), &warmed);
        let started = Instant::now();
        let (section, cache) = build(root.path(), &map, workers);
        assert_fresh(&cache, workers);
        println!(
            "{MAP}: {workers} worker(s), {} probe(s), {} byte(s), {:.1} s",
            section.probes,
            section.bytes.len(),
            started.elapsed().as_secs_f32()
        );
        sections.push(section);
    }
    println!(
        "{MAP}: {WARMING_WORKERS} worker(s) cold, {} probe(s), {warm_s:.1} s",
        warmed_section.probes
    );

    assert!(
        sections[0] == sections[1],
        "id 54 differs between one worker and four"
    );
    assert!(
        sections[0] == warmed_section,
        "id 54 differs between one worker and the cold build at {WARMING_WORKERS}"
    );
}
