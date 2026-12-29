//! SeamWindows (id 63) through `prl-build`: written for a seamless seam alone,
//! loaded back, changing no other section where the seam cuts no cell, and priced
//! in the Build Summary. Also the stage cache against a moved seam brush.
//! See: context/lib/build_pipeline.md §PRL section IDs (SeamWindows, id 63)

mod prl_build_support;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::OnceLock;

use postretro_level_format::cell_residency_set::DEFAULT_LEAD;
use postretro_level_format::content_root::content_root_for_map;
use postretro_level_format::level_load_cost::{
    LevelLoadCost, LevelLoadSections, LoadAssets, LoadTerm, ModelLoad, price_level_load,
};
use postretro_level_format::memory_target::SEAM_SIDE_BYTES;
use postretro_level_format::pool_window_cost::{
    PoolWindow, WindowCost, WindowedLightmapPools, WindowedPools, WindowedShPool, price_pool_window,
};
use postretro_level_format::prm::cache_filename_for_key;
use postretro_level_format::sh_held_compose::{HeldComposeWork, HeldShLevel, ShDirectPasses};
use postretro_level_format::sh_pool_cost::{ShDenseSlotTextures, sh_dense_slot_bytes};
use postretro_level_format::sh_pool_size::{ShPoolBound, ShPoolMap, ShSparseRows};
use postretro_level_format::{SectionId, read_container, read_section_data};
use postretro_level_loader::{LevelWorld, ShStreamSparseMetadata};
use postretro_render_cpu::sh_residency::plan_sh_residency;

use prl_build_support::{fixture_dir, prl_build};

/// The dev seam pair's first map, whose one seam is classic, without the data
/// script it finds beside its own folder.
fn classic_map() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev/maps/seam-pair-a.map");
    let map = std::fs::read_to_string(path).expect("read seam-pair-a.map");
    let script = "\"data_script\" \"../scripts/seam-pair.luau\"\n";
    assert_eq!(map.matches(script).count(), 1, "one data script");
    map.replace(script, "")
}

fn seamless_map() -> String {
    seamless(&classic_map())
}

fn seamless(map: &str) -> String {
    let name = "\"name\" \"pair_door\"\n";
    assert_eq!(map.matches(name).count(), 1, "one seam");
    map.replace(name, &format!("{name}\"mode\" \"seamless\"\n"))
}

/// `map` with its seam's brush drawn as the box from `min` to `max` instead, in
/// map units.
fn with_seam_over(map: &str, min: [i32; 3], max: [i32; 3]) -> String {
    let start = map.find("// brush pair_door").expect("the seam's brush");
    let end = start + map[start..].find('}').expect("the brush closes");
    let ([x0, y0, z0], [x1, y1, z1]) = (min, max);
    let sides: String = [
        format!("( {x0} 0 0 ) ( {x0} 1 0 ) ( {x0} 0 1 )"),
        format!("( {x1} 0 0 ) ( {x1} 0 1 ) ( {x1} 1 0 )"),
        format!("( 0 {y0} 0 ) ( 0 {y0} 1 ) ( 1 {y0} 0 )"),
        format!("( 0 {y1} 0 ) ( 1 {y1} 0 ) ( 0 {y1} 1 )"),
        format!("( 0 0 {z0} ) ( 1 0 {z0} ) ( 0 1 {z0} )"),
        format!("( 0 0 {z1} ) ( 0 1 {z1} ) ( 1 0 {z1} )"),
    ]
    .iter()
    .map(|points| format!("{points} DebugTextures/debug_floor_purple 0 0 0 1 1\n"))
    .collect();
    format!("{}{{\n{sides}{}", &map[..start], &map[end..])
}

/// `map` with a prefetch region naming `seam`, over the seam's own brush.
fn with_prefetch(map: &str, seam: &str) -> String {
    let entity = map
        .find("\"classname\" \"level_seam\"")
        .expect("a level_seam");
    let brush = &map[entity..];
    let open = brush.find("\n{\n").expect("a brush opens");
    let close = brush[open..].find("\n}\n").expect("a brush closes");
    let brush = &brush[open..open + close + 2];
    format!(
        "{}\n{{\n\"classname\" \"level_seam_prefetch\"\n\"seam\" \"{seam}\"{brush}\n}}\n",
        map.trim_end()
    )
}

fn build(out: &Path, name: &str, map_text: &str) -> (PathBuf, Output) {
    build_on(out, name, map_text, None)
}

/// `build` on the stage cache in `cache`, or on none.
fn build_on(out: &Path, name: &str, map_text: &str, cache: Option<&Path>) -> (PathBuf, Output) {
    let map = out.join(format!("{name}.map"));
    std::fs::write(&map, map_text).expect("write map");
    let prl = out.join(format!("{name}.prl"));
    let mut command = prl_build();
    match cache {
        Some(dir) => command.arg("--cache-dir").arg(dir),
        None => command.arg("--no-cache"),
    };
    let output = command
        .env("RUST_LOG", "info,seam_share=debug")
        .arg(&map)
        .arg("-o")
        .arg(&prl)
        .arg("--no-tui")
        .arg("--baked-root")
        .arg(out.join("baked"))
        .output()
        .expect("spawn prl-build");
    (prl, output)
}

struct Built {
    prl: PathBuf,
    /// Everything the build printed.
    text: String,
}

fn compile(out: &Path, name: &str, map_text: &str) -> Built {
    compile_on(out, name, map_text, None)
}

fn compile_on(out: &Path, name: &str, map_text: &str, cache: Option<&Path>) -> Built {
    let (prl, output) = build_on(out, name, map_text, cache);
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    assert!(
        output.status.success(),
        "`{name}` failed to compile\n{text}"
    );
    Built { prl, text }
}

/// The map with its seam classic, and with it seamless.
fn pair() -> &'static [Built; 2] {
    static PAIR: OnceLock<[Built; 2]> = OnceLock::new();
    PAIR.get_or_init(|| {
        let out = fixture_dir("pair");
        [
            compile(&out, "classic", &classic_map()),
            compile(&out, "seamless", &seamless_map()),
        ]
    })
}

fn load_world(prl: &Path) -> LevelWorld {
    postretro_level_loader::load_prl(prl.to_str().unwrap()).unwrap()
}

/// Every section's bytes by id.
fn sections(prl: &Path) -> BTreeMap<u32, Vec<u8>> {
    let mut cursor = std::io::Cursor::new(std::fs::read(prl).expect("read PRL"));
    let metadata = read_container(&mut cursor).expect("container");
    let ids: Vec<u32> = metadata
        .sections
        .iter()
        .map(|entry| entry.section_id)
        .collect();
    ids.into_iter()
        .map(|id| {
            let data = read_section_data(&mut cursor, &metadata, id)
                .expect("read section")
                .expect("the table names it");
            (id, data)
        })
        .collect()
}

#[test]
fn a_seamless_seam_that_cuts_no_cell_adds_its_window_and_changes_no_other_section() {
    // Over the whole map, so its brush ends at walls alone.
    let out = tempfile::tempdir().expect("temp output directory");
    let map = with_seam_over(&classic_map(), [0, 0, 0], [832, 384, 256]);
    let classic = compile(out.path(), "classic", &map);
    let seamless = compile(out.path(), "seamless", &seamless(&map));

    let world = load_world(&seamless.prl);
    let windows = world.seam_windows.as_ref().expect("a seamless seam");
    let record = windows.record_for(0).expect("the one seam's record");
    assert!(!record.seam_cells.is_empty(), "the doorway is open space");
    assert!(!record.sh_bound.is_empty(), "the map streams SH");
    assert!(record.lightmap_layers.lightmap > 0, "and a lightmap");

    let mut seamless = sections(&seamless.prl);
    let mut classic = sections(&classic.prl);
    assert!(seamless.remove(&(SectionId::SeamWindows as u32)).is_some());
    // The seam's mode sits in its own record and its map-entity companion.
    for section in [SectionId::Seams, SectionId::MapEntity] {
        let id = section as u32;
        assert_ne!(seamless.remove(&id), classic.remove(&id), "{section:?}");
    }
    assert!(
        !classic.contains_key(&(SectionId::SeamWindows as u32)),
        "a map of classic seams packs no windows"
    );
    assert!(
        seamless.keys().eq(classic.keys()),
        "{:?} vs {:?}",
        seamless.keys(),
        classic.keys()
    );
    for (id, bytes) in &classic {
        assert!(seamless[id] == *bytes, "section {id} differs");
    }
}

#[test]
fn moving_only_a_seams_brush_on_a_warm_cache_equals_a_cold_build() {
    let out = tempfile::tempdir().expect("temp output directory");
    let cache = out.path().join("cache");
    let cells = SectionId::Cells as u32;
    let mut built_cells = Vec::new();
    // The hallway runs on past the brush at both ends.
    for (name, west, east) in [("first", 640, 768), ("moved", 648, 736)] {
        let map = with_seam_over(&seamless_map(), [west, 160, 0], [east, 224, 128]);
        let warm = sections(&compile_on(out.path(), name, &map, Some(&cache)).prl);
        let cold = sections(&compile(out.path(), &format!("{name}-cold"), &map).prl);
        assert!(warm.keys().eq(cold.keys()), "{name}");
        for (id, bytes) in &cold {
            assert!(warm[id] == *bytes, "{name}: section {id} differs");
        }
        built_cells.push(cold[&cells].clone());
    }
    assert!(built_cells[0] != built_cells[1], "the brush moves cells");
}

#[test]
fn an_authored_region_for_the_seam_compiles_and_one_for_no_seam_fails_the_build() {
    let out = tempfile::tempdir().expect("temp output directory");
    let map = seamless_map();
    let built = compile(out.path(), "authored", &with_prefetch(&map, "pair_door"));
    let world = load_world(&built.prl);
    let windows = world.seam_windows.as_ref().expect("a seamless seam");
    let record = windows.record_for(0).expect("the one seam's record");
    assert_eq!(
        record.region_cells, record.seam_cells,
        "the region is the seam's own brush"
    );

    let (_, output) = build(out.path(), "unknown", &with_prefetch(&map, "pair_dor"));
    assert!(!output.status.success(), "an unknown seam fails the build");
    let text = [output.stdout, output.stderr].concat();
    let text = String::from_utf8_lossy(&text);
    assert!(text.contains("unknown seam `pair_dor`"), "{text}");
}

/// Bundles and models where a build and the runtime both find them.
struct BuiltAssets {
    materials: PathBuf,
    content: PathBuf,
}

impl LoadAssets for BuiltAssets {
    fn material_sidecar(&mut self, key: &[u8; 32]) -> Option<Vec<u8>> {
        let name = format!("{}.prm", cache_filename_for_key(key));
        std::fs::read(self.materials.join(name)).ok()
    }

    fn model(&mut self, handle: &str) -> Option<ModelLoad> {
        let model = postretro_model::gltf_loader::load_model(&self.content.join(handle)).ok()?;
        Some(postretro_model::load_cost::model_load(&model))
    }
}

/// The one window and the level's own load, priced from the written file as
/// the runtime reads it.
fn runtime_price(prl: &Path) -> (WindowCost, LevelLoadCost) {
    let file = std::fs::read(prl).expect("read PRL");
    let metadata = read_container(&mut std::io::Cursor::new(&file)).expect("container");
    let sections = LevelLoadSections::from_prl(&file, &metadata).expect("priced sections");
    let level = sections.load();
    let lightmap = level.lightmap.expect("a lightmap");
    assert!(lightmap.streamed, "the map streams its lightmap");

    let world = load_world(prl);
    let manifest = world.sh_stream_manifest().expect("the map streams SH");
    let plan = plan_sh_residency(manifest, &world.cells, world.baked_max_lead()).unwrap();
    let sources = manifest.sources();
    let animated_direct_compose = sources.animated_direct_delta.is_some();
    let rows = |source: &ShStreamSparseMetadata, binds_descriptors: bool| {
        ShSparseRows {
            section_id: source.section_id,
            affinity_dims: source.affinity_dims,
            tile_dimension: source.tile_dimension,
            valid_probe_masks: &source.valid_probe_masks,
            cell_levels: &source.cell_levels,
            affinity_offsets: &source.affinity_offsets,
            affinity_light_count: source.affinity_lights.len(),
            descriptor_indices: binds_descriptors
                .then_some(source.animation_descriptor_indices.len()),
        }
        .family()
        .unwrap()
    };
    let map = ShPoolMap {
        dense_slots: plan.whole_dense_slots,
        slot_bytes: sh_dense_slot_bytes(ShDenseSlotTextures {
            indirect_format: manifest.base().irradiance_format,
            direct_format: sources
                .direct
                .as_ref()
                .map(|direct| direct.irradiance_format),
            // The map has no mover to gate a static direct term.
            direct_compose: sources.direct_delta.is_some() || animated_direct_compose,
            animated_direct_compose,
        })
        .unwrap(),
        families: [
            (&sources.indirect_delta, true),
            (&sources.direct_delta, false),
            (&sources.animated_direct_delta, true),
        ]
        .into_iter()
        .filter_map(|(source, binds)| Some(rows(source.as_ref()?, binds)))
        .collect(),
    };

    let windows = world.seam_windows.as_ref().expect("a seamless seam");
    let record = windows.record_for(0).expect("the one seam's record");
    let window = PoolWindow {
        sh: ShPoolBound::from_entry(&record.sh_bound[0], &manifest.cluster_directory().resources)
            .unwrap(),
        lightmap: record.lightmap_layers,
    };
    let pools = WindowedPools {
        sh: Some(WindowedShPool {
            map,
            whole_map: plan.pool_bound.clone(),
        }),
        lightmap: WindowedLightmapPools::of_indices(lightmap.lightmap, lightmap.shadowmask),
    };
    let mut assets = BuiltAssets {
        materials: prl.with_file_name("baked").join("materials"),
        content: content_root_for_map(&prl.with_extension("map")),
    };
    (
        price_pool_window(&pools, &window).unwrap(),
        price_level_load(&level, &mut assets),
    )
}

/// What the runtime composes before a player enters the one seam, from the
/// written file as it reads it: the seam cells' id-51 sets at its lead.
fn runtime_settle(prl: &Path) -> HeldComposeWork {
    let world = load_world(prl);
    let manifest = world.sh_stream_manifest().expect("the map streams SH");
    let directory = manifest.cluster_directory();
    let sources = manifest.sources();
    let residency = world.cell_residency_set.as_ref().expect("id 51");
    let windows = world.seam_windows.as_ref().expect("a seamless seam");
    let record = windows.record_for(0).expect("the one seam's record");
    let settled: BTreeSet<u32> = record
        .seam_cells
        .iter()
        .flat_map(|&cell| residency.entries_for(cell as usize))
        .filter(|entry| entry.lead <= DEFAULT_LEAD)
        .map(|entry| entry.cell_id)
        .collect();
    assert!(directory.cluster_hints.is_empty(), "the map pins nothing");
    let clusters: Vec<u32> = (0..)
        .zip(&directory.clusters)
        .filter(|(_, cluster)| {
            let start = cluster.member_start as usize;
            let members = &directory.members[start..start + cluster.member_count as usize];
            members.iter().any(|cell| settled.contains(cell))
        })
        .map(|(id, _)| id)
        .collect();
    let animated = sources.animated_direct_delta.is_some();
    HeldShLevel {
        directory,
        grid_dimensions: manifest.base().grid_dimensions,
        probes: &manifest.base().probes,
        direct_base: sources.direct.is_some(),
        // The map has no mover to gate a static direct term.
        passes: ShDirectPasses {
            direct: sources.direct_delta.is_some() || animated,
            animated,
        },
    }
    .compose_work(&clusters)
    .unwrap()
}

#[test]
fn the_build_summary_counts_the_rows_the_runtime_settles_for_a_seamless_seam_alone() {
    let [classic, seamless] = pair();
    let work = runtime_settle(&seamless.prl);
    assert!(work.rows > 0, "the seam's cells hold probes");
    let line = format!(
        "  entering this map here: {} rows of probe lighting for the whole seam, {} row-passes, \
         {} frames; composing takes at least ",
        work.rows, work.row_passes, work.frames,
    );
    let printed = |built: &Built, text: &str| built.text.matches(text).count();
    assert_eq!(
        printed(seamless, &line),
        1,
        "`{line}` in\n{}",
        seamless.text
    );
    assert_eq!(printed(seamless, "\n  leaving it here: "), 1);
    for text in ["entering this map here", "leaving it here"] {
        assert_eq!(printed(classic, text), 0, "a classic seam costs neither");
    }
}

#[test]
fn the_build_summary_prices_a_seamless_window_as_the_runtime_sizes_it_and_no_classic_one() {
    let [classic, seamless] = pair();
    assert!(
        !classic.text.contains("Seam window"),
        "a classic seam has no window to price:\n{}",
        classic.text
    );

    let (window, load) = runtime_price(&seamless.prl);
    let window_bytes = window.shrink.total().max(window.first_pool.total());
    let mib = |bytes: u64| format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0));
    // The map's player start makes its share a lower bound.
    let line = format!(
        "Seam window \"pair_door\": {} of lighting; this map's share while the seam holds two \
         maps: at least {} of {}",
        mib(window_bytes),
        mib(window_bytes + load.total()),
        mib(SEAM_SIDE_BYTES),
    );
    assert_eq!(
        seamless.text.matches(&line).count(),
        1,
        "`{line}` in\n{}",
        seamless.text
    );

    // To the byte: a term this small a map rounds away still has to be priced.
    let mut exact = vec![format!("Seam window \"pair_door\": {window_bytes} bytes")];
    exact.extend(
        load.terms()
            .map(|(term, bytes)| format!("Level load, {}: {bytes} bytes", term.label())),
    );
    for line in exact {
        assert!(
            seamless.text.contains(&line),
            "`{line}` in\n{}",
            seamless.text
        );
    }
    for term in [LoadTerm::WorldGeometry, LoadTerm::WorldTextures] {
        assert!(load.bytes(term) > 0, "the map loads {}", term.label());
    }
}
