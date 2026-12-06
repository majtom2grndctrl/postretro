// In-process fixture builds for the digest-once tests: the PRL, the digests taken, the `[cache]` lines, each stage's entry reads and writes.
// See: context/lib/testing_guide.md §3 (Log assertions)

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use postretro_test_log_capture::LogCapture;

use crate::bake_counters::{BakeCounts, counted};
use crate::cache::{CacheTestAccess, StageCache};

/// A sealed hall with a pool under animated lights: it places a reflection
/// probe, bakes the SDF atlas for an animated sdf light and ships ids 22,
/// 24, 25, 27, 34, 52 and 59.
pub(super) const REFLECTION_PROBE_LIGHTS: &str =
    include_str!("../../tests/fixtures/reflection_probe_lights.map");

/// A sealed room with static lights, one animated light and two sliding
/// plates: the mover light gate's animated tier reads ids 24 and 25.
pub(super) fn mover_light_gate_map() -> String {
    std::fs::read_to_string(crate::fixture_pipeline::fixture_path(
        "test_mover_light_gate",
    ))
    .expect("the mover light gate fixture")
}

/// What one fixture build left.
pub(super) struct Build {
    pub(super) prl: PathBuf,
    pub(super) counts: BakeCounts,
    /// The orchestrator thread's `[cache]` info lines, in order.
    pub(super) cache_lines: Vec<String>,
    /// The build's own cache handle, when cached: what each stage read and
    /// wrote, whatever thread it ran on.
    cache: Option<StageCache>,
}

impl Build {
    /// What this build read and wrote of `stage`'s entries.
    pub(super) fn access(&self, stage: &str) -> CacheTestAccess {
        self.cache
            .as_ref()
            .expect("a cached build")
            .test_access(stage)
    }

    /// The file names of the `stage` entries this build wrote.
    pub(super) fn written(&self, stage: &str) -> Vec<String> {
        self.cache
            .as_ref()
            .expect("a cached build")
            .test_written_entries(stage)
    }

    /// Whether some `[cache]` line names `stage` with `outcome` (`hit` or
    /// `miss`) right after it.
    pub(super) fn logged(&self, stage: &str, outcome: &str) -> bool {
        let line = format!("[cache] {stage} {outcome}");
        self.cache_lines
            .iter()
            .any(|logged| logged.starts_with(&line))
    }
}

/// Compile `map` in process to `<root>/<name>.prl`, always from
/// `<root>/maps/fixture.map`, warm over `<root>/cache` when `cached`, with SH
/// bodies kept so ids 27 and 34 decode whole, at lightmap density `density`.
pub(super) fn compile_map(
    root: &Path,
    name: &str,
    map: &str,
    cached: bool,
    density: &str,
) -> Build {
    let map_path = root.join("maps/fixture.map");
    std::fs::create_dir_all(map_path.parent().unwrap()).unwrap();
    std::fs::write(&map_path, map).unwrap();
    let out = root.join(format!("{name}.prl"));
    let path = |p: &Path| p.to_string_lossy().into_owned();
    let mut argv = vec![
        path(&map_path),
        "-o".to_owned(),
        path(&out),
        "--baked-root".to_owned(),
        path(&root.join("baked")),
        "--whole-load-sh".to_owned(),
        "--lightmap-density".to_owned(),
        density.to_owned(),
    ];
    if cached {
        argv.extend(["--cache-dir".to_owned(), path(&cache_dir(root))]);
    } else {
        argv.push("--no-cache".to_owned());
    }
    let args = crate::parse_args_from(argv.into_iter()).expect("arguments parse");
    let cache = crate::construct_stage_cache(&args);
    // Clones share the test seams' tallies, so this one sees the build's.
    let handle = cache.clone();
    let (cache_lines, counts) = counted(2, || {
        // The pipeline orchestrates on this worker; its stage lines log here.
        let logs = LogCapture::start();
        crate::pipeline::lightmap_stage::with_reach_verify(false, || {
            crate::pipeline::run(
                &args,
                cache,
                Instant::now(),
                Arc::new(crate::reporter::PlainReporter::new(
                    Instant::now(),
                    crate::logger::LogSink::default(),
                )),
                Arc::new(crate::governor::Governor::new(2, false)),
            )
        })
        .expect("the fixture compiles");
        logs.records()
            .into_iter()
            .filter(|record| record.level == log::Level::Info)
            .map(|record| record.message)
            .filter(|message| message.starts_with("[cache]"))
            .map(without_timing)
            .collect::<Vec<_>>()
    });
    Build {
        prl: out,
        counts,
        cache_lines,
        cache: handle,
    }
}

/// The cache directory every cached [`compile_map`] under `root` shares.
fn cache_dir(root: &Path) -> PathBuf {
    root.join("cache")
}

/// Delete every `stage` entry `build` wrote under `root`, as a sweep evicting
/// them would, leaving the rest of the cache as it stands; returns how many.
pub(super) fn remove_written(root: &Path, build: &Build, stage: &str) -> usize {
    // An entry two equal keys wrote is listed twice and stored once.
    let names: std::collections::BTreeSet<String> = build.written(stage).into_iter().collect();
    for name in &names {
        std::fs::remove_file(cache_dir(root).join(name))
            .unwrap_or_else(|error| panic!("{stage} entry {name} is stored: {error}"));
    }
    names.len()
}

/// `message` without a trailing wall time (`, in 0.2 ms`), which differs
/// between otherwise equal builds.
fn without_timing(message: String) -> String {
    match message.rsplit_once(", in ") {
        Some((head, tail)) if tail.ends_with(" ms") => head.to_string(),
        _ => message,
    }
}

/// `map` with `text` inserted before the closing brace of its first entity,
/// worldspawn: a brush added to the static world.
pub(super) fn with_world_brush(map: &str, text: &str) -> String {
    let worldspawn = map.find("\"worldspawn\"").expect("a worldspawn");
    let open = map[..worldspawn].rfind('{').expect("worldspawn opens");
    let mut depth = 0;
    let close = map[open..]
        .char_indices()
        .find_map(|(at, c)| {
            match c {
                '{' => depth += 1,
                '}' => depth -= 1,
                _ => {}
            }
            (depth == 0).then_some(open + at)
        })
        .expect("worldspawn closes");
    format!("{}{text}{}", &map[..close], &map[close..])
}

/// An axis-aligned box brush from `min` to `max`, map units, Quake axes.
pub(super) fn box_brush(min: [i32; 3], max: [i32; 3]) -> String {
    const TEXTURE: &str = "50-free-textures/concrete_stone_021 0 0 0 1 1";
    let [x0, y0, z0] = min;
    let [x1, y1, z1] = max;
    format!(
        "{{\n\
         ( {x0} 0 0 ) ( {x0} 1 0 ) ( {x0} 0 1 ) {TEXTURE}\n\
         ( {x1} 0 0 ) ( {x1} 0 1 ) ( {x1} 1 0 ) {TEXTURE}\n\
         ( 0 {y0} 0 ) ( 0 {y0} 1 ) ( 1 {y0} 0 ) {TEXTURE}\n\
         ( 0 {y1} 0 ) ( 1 {y1} 0 ) ( 0 {y1} 1 ) {TEXTURE}\n\
         ( 0 0 {z0} ) ( 1 0 {z0} ) ( 0 1 {z0} ) {TEXTURE}\n\
         ( 0 0 {z1} ) ( 0 1 {z1} ) ( 1 0 {z1} ) {TEXTURE}\n\
         }}\n"
    )
}
