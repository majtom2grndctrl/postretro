// Direct SH section memo (D2, D3, X2): served whole with no re-pack, missed on entry, order and grid change, marking.
// See: context/lib/build_pipeline.md §Build Cache (Direct probe-point bakes) · context/lib/testing_guide.md §3

use std::collections::HashSet;
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use postretro_level_format::direct_sh_volume::DirectShVolumeSection;
use postretro_level_format::{SectionId, read_container, read_section_data};
use postretro_test_log_capture::LogCapture;

use super::DIRECT_SH_SECTION_STAGE_ID;
use crate::affinity_grid::AFFINITY_FACTOR;
use crate::bake_control::BakeControl;
use crate::bake_counters::counted;
use crate::cache::{CacheKey, StageCache};
use crate::delta_sh_cache::ProbeEntryTally;
use crate::direct_sh_bake::{
    DIRECT_SH_STAGE_ID, DirectBakeInputs, bake_direct_sh_volume_with_tally, direct_reach_csr,
};
use crate::governor::Governor;
use crate::light_namespaces::{AnimatedBakedLights, StaticBakedLights};
use crate::map_data::MapLight;
use crate::probe_entry_locality_tests::{Scene, far_face, point, two_rooms};
use crate::probe_grid::ProbeGrid;
use crate::reporter::StageProgress;
use crate::sh_bake::{ShBakeCtx, ShConfig};
use crate::texel_footprint::NO_EMBEDDED_EMITTERS;

const CONFIG: ShConfig = ShConfig { probe_spacing: 1.0 };

/// What one id-35 bake left.
struct Bake {
    section: DirectShVolumeSection,
    tally: ProbeEntryTally,
    /// Probe tiles packed: zero when the section memo served the section.
    packs: u64,
    /// The stage's progress units, cached and fresh.
    cached: usize,
    fresh: usize,
}

/// Bake id 35 over `scene` and `lights` on a counting pool of two, with the
/// probe grid edited by `edit_grid` before the bake reads it.
fn bake_over(
    scene: &Scene,
    lights: &[MapLight],
    edit_grid: impl Fn(&mut ProbeGrid<'_>),
    cache: Option<&StageCache>,
) -> Bake {
    let static_lights = StaticBakedLights::from_lights(lights);
    let animated_lights = AnimatedBakedLights::from_lights(lights);
    let sh_ctx = ShBakeCtx {
        bounce_materials: None,
        bvh: &scene.bvh,
        primitives: &scene.primitives,
        geometry: &scene.geometry,
        tree: &scene.tree,
        exterior_leaves: &scene.exterior,
        static_lights: &static_lights,
        animated_lights: &animated_lights,
        total_light_count: lights.len(),
    };
    let inputs = DirectBakeInputs {
        sh_ctx: &sh_ctx,
        portals: &[],
        embedded_emitters: &NO_EMBEDDED_EMITTERS,
    };
    let mut grid = inputs.own_grid(&CONFIG);
    edit_grid(&mut grid);
    let progress = StageProgress::indeterminate();
    let control = BakeControl::new(Arc::new(Governor::new(2, false)), &progress);
    let ((section, tally), counts) = counted(2, || {
        bake_direct_sh_volume_with_tally(&inputs, &grid, &CONFIG, cache, &control)
    });
    Bake {
        section,
        tally,
        packs: counts.direct_sh_probe_packs,
        cached: progress.cached(),
        fresh: progress.fresh(),
    }
}

fn bake(scene: &Scene, lights: &[MapLight], cache: Option<&StageCache>) -> Bake {
    bake_over(scene, lights, |_| {}, cache)
}

/// Room A's static light and room B's, each reaching only its own room.
fn room_lights() -> Vec<MapLight> {
    vec![point([3.5, 3.0, 3.5]), point([33.0, 3.0, 3.0])]
}

/// Three static lights in room A, every probe near the crate in reach of
/// all three, with distinct colours and strengths.
fn crowded_lights() -> Vec<MapLight> {
    let mut lights = vec![
        point([3.5, 3.0, 3.5]),
        point([2.25, 2.0, 4.1]),
        point([4.3, 2.6, 1.9]),
    ];
    lights[1].color = [0.31, 0.77, 0.52];
    lights[1].intensity = 1.37;
    lights[2].color = [0.93, 0.18, 0.64];
    lights[2].intensity = 0.71;
    lights
}

fn total_probes(section: &DirectShVolumeSection) -> u64 {
    section
        .grid_dimensions
        .iter()
        .map(|&d| u64::from(d))
        .product()
}

fn fresh_cache() -> (tempfile::TempDir, StageCache) {
    let dir = tempfile::tempdir().expect("cache dir");
    let cache = StageCache::new(dir.path()).expect("cache");
    (dir, cache)
}

/// A miss of the section memo: it was probed and missed, then filed anew;
/// every probe re-packs and the assembly counts fresh.
fn assert_section_miss(cache: &StageCache, warm: &Bake, case: &str) {
    let access = cache.test_access(DIRECT_SH_SECTION_STAGE_ID);
    assert_eq!(
        (access.read_attempts, access.read_hits, access.writes),
        (1, 0, 1),
        "{case}: the section memo misses and files the new section"
    );
    assert_eq!(
        warm.packs,
        total_probes(&warm.section),
        "{case}: every probe re-packs"
    );
    assert_eq!(
        warm.fresh,
        warm.tally.misses + 1,
        "{case}: the assembly ran"
    );
}

// AC D2 (P19): a build whose every per-light entry hits, over the same light
// order and grid, serves the section from the memo: it reads no per-light
// entry, packs no probe, counts every unit cached and equals cold. The seed
// build packs every probe once.
#[test]
fn an_all_hit_build_serves_the_section_and_packs_no_probe() {
    let scene = two_rooms(1.0, &[]);
    let lights = room_lights();
    let (_dir, cache) = fresh_cache();
    let seed = bake(&scene, &lights, Some(&cache));
    assert_eq!(seed.packs, total_probes(&seed.section), "the seed packs");
    assert_eq!(seed.tally.hits, 0);
    assert!(seed.tally.misses > 0);

    cache.clear_test_accesses();
    let warm = bake(&scene, &lights, Some(&cache));
    let cold = bake(&scene, &lights, None);
    assert!(
        warm.section == cold.section,
        "the served section equals cold"
    );
    assert_eq!(warm.packs, 0, "a hit packs no probe");
    assert_eq!(
        warm.tally,
        ProbeEntryTally {
            hits: seed.tally.misses,
            misses: 0
        },
        "every entry counts as served"
    );
    assert_eq!(
        (warm.cached, warm.fresh),
        (seed.tally.misses + 1, 0),
        "every unit, the assembly included, is cached"
    );
    let section = cache.test_access(DIRECT_SH_SECTION_STAGE_ID);
    assert_eq!((section.read_hits, section.writes), (1, 0));
    let entries = cache.test_access(DIRECT_SH_STAGE_ID);
    assert_eq!(
        (entries.read_attempts, entries.writes),
        (0, 0),
        "a section hit reads and writes no per-light entry"
    );
}

// AC D2 (P19): a changed entry (room A's light recoloured) misses the
// section; only that light's entries re-bake, and warm equals cold.
#[test]
fn a_changed_entry_misses_the_section_and_equals_cold() {
    let scene = two_rooms(1.0, &[]);
    let lights = room_lights();
    let (_dir, cache) = fresh_cache();
    let seed = bake(&scene, &lights, Some(&cache));
    let mut edited = lights.clone();
    edited[0].color = [0.2, 0.9, 0.4];

    cache.clear_test_accesses();
    let warm = bake(&scene, &edited, Some(&cache));
    let cold = bake(&scene, &edited, None);
    assert!(warm.section == cold.section, "warm equals cold");
    assert!(warm.section != seed.section, "the edit changes the section");
    assert_section_miss(&cache, &warm, "recolour");
    assert!(
        warm.tally.hits > 0 && warm.tally.misses > 0,
        "{:?}",
        warm.tally
    );
    let entries = cache.test_access(DIRECT_SH_STAGE_ID);
    assert_eq!(
        (entries.read_hits, entries.writes),
        (1, 1),
        "room B's entry hits, room A's re-bakes"
    );
}

// AC D2 (P19): two lights reaching one probe swapped in file order. Each
// per-light key folds the light's content, never its position, so every
// entry hits; the section key folds them in light order, so it misses, and
// the per-probe sum in the new order equals cold. With a third light ahead
// of them, the swap changes the f32 sum, so serving the old section would
// be wrong.
#[test]
fn two_lights_at_a_shared_probe_swapped_in_file_order_miss_the_section() {
    let scene = two_rooms(1.0, &[]);
    let lights = crowded_lights();
    let (_dir, cache) = fresh_cache();
    let seed = bake(&scene, &lights, Some(&cache));
    let mut swapped = lights.clone();
    swapped.swap(1, 2);

    cache.clear_test_accesses();
    let warm = bake(&scene, &swapped, Some(&cache));
    let cold = bake(&scene, &swapped, None);
    assert!(warm.section == cold.section, "warm equals cold");
    assert_eq!(warm.tally.misses, 0, "every per-light entry hits");
    assert_section_miss(&cache, &warm, "swap");
    assert!(
        cold.section != seed.section,
        "the swap moves the summed bytes, so the order must key the section"
    );
}

// AC D2 (P19): a face added far from every light grows the grid by one
// affinity brick on the low side. Each light's entry keys its cells by
// world lattice, so every entry hits; the section lies on another grid, so
// it misses, and warm equals cold.
#[test]
fn a_grid_grown_away_from_every_light_misses_the_section() {
    let lights = room_lights();
    let (_dir, cache) = fresh_cache();
    let seed = bake(&two_rooms(1.0, &[]), &lights, Some(&cache));
    let grown = two_rooms(1.0, &[far_face()]);

    cache.clear_test_accesses();
    let warm = bake(&grown, &lights, Some(&cache));
    let cold = bake(&grown, &lights, None);
    assert!(warm.section == cold.section, "warm equals cold");
    assert_ne!(
        warm.section.grid_dimensions, seed.section.grid_dimensions,
        "the grid grew"
    );
    assert_eq!(warm.tally.misses, 0, "every per-light entry hits");
    assert_section_miss(&cache, &warm, "grid growth");
}

/// A valid probe whose affinity cell no light of `lights` reaches.
fn unreached_valid_probe(grid: &ProbeGrid<'_>, lights: &[MapLight]) -> usize {
    let lights: Vec<&MapLight> = lights.iter().collect();
    let csr = direct_reach_csr(&grid.flood, &lights);
    let reached: HashSet<u32> = csr.per_light_cells.iter().flatten().copied().collect();
    let [nx, ny, _] = grid.layout.dims.map(|d| d as usize);
    let [ax, ay, _] = csr.affinity_dims.map(|d| d as usize);
    let factor = AFFINITY_FACTOR as usize;
    (0..grid.layout.total_probes())
        .find(|&probe| {
            let (x, y, z) = (probe % nx, probe / nx % ny, probe / (nx * ny));
            let cell = x / factor + y / factor * ax + z / factor * ax * ay;
            grid.layout.validity[probe] != 0 && !reached.contains(&(cell as u32))
        })
        .expect("the gap between the rooms holds valid probes no light reaches")
}

// AC D2 (P19): a probe in a cell no light reaches turns invalid, as a seal
// change would leave it. No per-light key folds that cell, so every entry
// hits; the section packs that probe's tile from its validity, so it
// misses, and warm equals cold.
#[test]
fn a_validity_change_in_a_cell_no_light_reaches_misses_the_section() {
    let scene = two_rooms(1.0, &[]);
    let lights = room_lights();
    let (_dir, cache) = fresh_cache();
    let seed = bake(&scene, &lights, Some(&cache));
    let invalidate = |grid: &mut ProbeGrid<'_>| {
        let probe = unreached_valid_probe(grid, &lights);
        grid.layout.validity[probe] = 0;
    };

    cache.clear_test_accesses();
    let warm = bake_over(&scene, &lights, invalidate, Some(&cache));
    let cold = bake_over(&scene, &lights, invalidate, None);
    assert!(warm.section == cold.section, "warm equals cold");
    assert!(
        cold.section != seed.section,
        "an invalid probe packs another tile than a valid unlit one"
    );
    assert_eq!(warm.tally.misses, 0, "every per-light entry hits");
    assert_section_miss(&cache, &warm, "validity");
}

/// Every entry file under `dir`, the start-of-build sweep's total.
fn entry_bytes(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|file| file.path().is_file())
        .map(|file| file.metadata().unwrap().len())
        .sum()
}

/// One build of `lights` over `scene` against a cache opened for `map`
/// under `budget`, its use record filed at the end.
fn recorded_bake(
    dir: &Path,
    map: &Path,
    budget: u64,
    scene: &Scene,
    lights: &[MapLight],
) -> (Bake, crate::cache::CacheTestAccess) {
    let cache = StageCache::open_for_build(dir, map, budget).expect("cache");
    let baked = bake(scene, lights, Some(&cache));
    let access = cache.test_access(DIRECT_SH_STAGE_ID);
    cache.finish_successful_build(u64::MAX);
    (baked, access)
}

// AC D3 (P7): a no-op served by the section memo stands in for every
// per-light entry the section summarizes, so the sweep spares them. Newer
// unspared bytes than the entries, twice their size, then a sweep that must
// reclaim half: it takes the per-light entries first unless the no-op
// marked them. A one-light edit after it re-bakes only that light's
// entries, and warm equals cold.
#[test]
fn after_a_section_hit_and_a_sweep_a_light_edit_rebakes_only_that_light() {
    let scene = two_rooms(1.0, &[]);
    let lights = room_lights();
    let root = tempfile::tempdir().expect("root");
    let map = root.path().join("rooms.map");
    std::fs::write(&map, "// the cache's records name this map\n").unwrap();
    let dir = root.path().join("cache");
    let (base, _) = recorded_bake(&dir, &map, u64::MAX, &scene, &lights);
    let (no_op, no_op_access) = recorded_bake(&dir, &map, u64::MAX, &scene, &lights);
    assert_eq!(no_op.packs, 0, "the no-op is served by the section memo");
    assert_eq!(
        no_op_access.read_attempts, 0,
        "and reads no per-light entry"
    );

    let junk = 2 * entry_bytes(&dir);
    let mut bytes = vec![0u8; junk as usize];
    blake3::Hasher::new()
        .update(b"incompressible")
        .finalize_xof()
        .fill(&mut bytes);
    StageCache::new(&dir).unwrap().put(
        &CacheKey::new("direct sh section test junk", 1, b"junk"),
        &bytes,
    );
    let budget = entry_bytes(&dir) - junk / 2;

    let mut edited = lights.clone();
    edited[0].intensity = 1.4;
    let (warm, access) = recorded_bake(&dir, &map, budget, &scene, &edited);
    assert!(
        warm.section == bake(&scene, &edited, None).section,
        "warm equals cold"
    );
    assert!(warm.section != base.section, "the edit changes the section");
    assert_eq!(
        (access.read_hits, access.writes),
        (1, 1),
        "room B's entry survived the sweep and hits; room A's re-bakes"
    );
    assert_eq!(
        warm.tally.misses + warm.tally.hits,
        base.tally.misses,
        "every entry was probed"
    );
    assert!(
        warm.tally.hits > 0 && warm.tally.misses > 0,
        "{:?}",
        warm.tally
    );
}

/// The id-35 bytes of the PRL at `path`.
fn direct_section_of(prl: &[u8]) -> Option<Vec<u8>> {
    let mut cursor = Cursor::new(prl);
    let meta = read_container(&mut cursor).unwrap();
    read_section_data(&mut cursor, &meta, SectionId::DirectShVolume as u32).unwrap()
}

/// Compile the mover light gate fixture to `<root>/<name>.prl`, warm over
/// `cache` or `--no-cache`, and return the PRL and its `[cache]` lines.
fn compile(
    root: &Path,
    name: &str,
    cache: Option<StageCache>,
    cached: bool,
) -> (Vec<u8>, Vec<String>) {
    let map = root.join("maps/fixture.map");
    let out = root.join(format!("{name}.prl"));
    let path = |p: &Path| p.to_string_lossy().into_owned();
    let mut argv = vec![
        path(&map),
        "-o".to_owned(),
        path(&out),
        "--baked-root".to_owned(),
        path(&root.join("baked")),
        "--whole-load-sh".to_owned(),
        "--lightmap-density".to_owned(),
        "0.25".to_owned(),
    ];
    if cached {
        argv.extend(["--cache-dir".to_owned(), path(&root.join("cache"))]);
    } else {
        argv.push("--no-cache".to_owned());
    }
    let args = crate::parse_args_from(argv.into_iter()).expect("arguments parse");
    let cache = cache.or_else(|| crate::construct_stage_cache(&args));
    let (lines, _) = counted(2, || {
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
            .collect::<Vec<_>>()
    });
    (std::fs::read(out).expect("the build wrote its PRL"), lines)
}

/// The args a cached build of `<root>/maps/fixture.map` opens its cache with.
fn cached_args(root: &Path) -> crate::Args {
    let path = |p: &Path| p.to_string_lossy().into_owned();
    crate::parse_args_from(
        [
            path(&root.join("maps/fixture.map")),
            "-o".to_owned(),
            path(&root.join("stopped.prl")),
            "--cache-dir".to_owned(),
            path(&root.join("cache")),
        ]
        .into_iter(),
    )
    .expect("arguments parse")
}

// AC X2 (P16): a build stopped right after it files the direct SH section
// entry, before the stage ends, leaves an entry keyed on its full content:
// the re-run serves it and equals a cold build.
#[test]
fn a_build_stopped_after_the_section_entry_reruns_equal_to_cold() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let map = std::fs::read_to_string(crate::fixture_pipeline::fixture_path(
        "test_mover_light_gate",
    ))
    .expect("the mover light gate fixture");
    let path = root.join("maps/fixture.map");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, map).unwrap();
    let (cold, _) = compile(root, "cold", None, false);

    let filed = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&filed);
    let stopping = crate::construct_stage_cache(&cached_args(root))
        .expect("a cached build")
        .with_entry_write_hook(move |stage| {
            if stage == DIRECT_SH_SECTION_STAGE_ID {
                counter.fetch_add(1, Ordering::SeqCst);
                panic!("the build stops after the direct SH section entry is filed");
            }
        });
    let stopped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        compile(root, "stopped", Some(stopping), true)
    }));
    assert!(stopped.is_err(), "the hook stops the build");
    assert_eq!(filed.load(Ordering::SeqCst), 1, "the entry is filed");

    let (rerun, lines) = compile(root, "rerun", None, true);
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with(&format!("[cache] {DIRECT_SH_SECTION_STAGE_ID} hit"))),
        "the re-run serves the filed section: {lines:#?}"
    );
    assert!(
        direct_section_of(&rerun).is_some(),
        "the fixture ships id 35"
    );
    assert!(rerun == cold, "the re-run equals cold");
}
