// Capture reach on a glossy map, heavy (AC 23): a clipped capture differs from full reach only where a full-reach ray read past the reach, and exactly those probes read approximate with a projected time.
// In process through the production pipeline, so each build's per-ray notes can be read back. `#[ignore]`d; run on demand with
// `nice -n 10 cargo test -p postretro-level-compiler --bin prl-build -j 6 -- --ignored clipped_glossy_capture_differs_only_past_reach --nocapture`
// See: context/lib/build_pipeline.md §Build Cache (Bake fidelity) · resource_management.md §5.2

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use log::Level;
use postretro_level_format::octahedral::irradiance_tile_source_texel;
use postretro_level_format::reflection_probes::{
    REFLECTION_PROBE_TILE_BORDER, ReflectionProbesSection,
};
use postretro_level_format::{SectionId, read_container, read_section_data};
use postretro_test_log_capture::LogCapture;

use super::probe_reach::TexelNote;
use super::{TexelNotes, take_texel_notes};

/// The glossy fixture: sealed, with a doorway onto a side wing. Its boxes
/// fill its rooms, so at the default reach, twice each box corner, no ray
/// clips; the author reach clips there.
const MAP: &str = "glossy-reflections-test";
/// An author reach under every box corner: each probe reads its own box
/// whole and clips every view past its corner, through the doorway or
/// across the main room past a small box.
const REACH: &str = "1";

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A content root under `root` holding a copy of `map`, every other
/// `content/dev` entry linked beside `maps/`.
pub(super) fn scratch_content(root: &Path, map: &str) -> PathBuf {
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

/// One `--no-cache` in-process build of `map` with `extra` flags, keeping
/// the probe stage's texel notes: its id 54 and those notes.
fn build(
    root: &Path,
    map: &Path,
    name: &str,
    extra: &[&str],
) -> (ReflectionProbesSection, TexelNotes) {
    let out = root.join(format!("{name}.prl"));
    let mut argv = vec![
        map.to_string_lossy().into_owned(),
        "--baked-root".to_owned(),
        root.join("baked").to_string_lossy().into_owned(),
        "-o".to_owned(),
        out.to_string_lossy().into_owned(),
        "--no-cache".to_owned(),
        "--glossy-reflections".to_owned(),
    ];
    argv.extend(extra.iter().map(|arg| (*arg).to_owned()));
    let mut args = crate::parse_args_from(argv.into_iter()).expect("arguments parse");
    args.reflection_probe_texel_notes = true;
    let reporter: Arc<dyn crate::reporter::Reporter> = Arc::new(
        crate::reporter::PlainReporter::new(Instant::now(), crate::logger::LogSink::default()),
    );
    crate::pipeline::lightmap_stage::with_reach_verify(false, || {
        crate::pipeline::run(
            &args,
            None,
            Instant::now(),
            reporter,
            Arc::new(crate::governor::Governor::new(6, false)),
        )
    })
    .expect("the map compiles");
    let notes = take_texel_notes().expect("the probe stage filed its notes");
    let bytes = std::fs::read(&out).expect("read the PRL");
    let mut reader = std::io::Cursor::new(&bytes);
    let metadata = read_container(&mut reader).unwrap();
    let data = read_section_data(&mut reader, &metadata, SectionId::ReflectionProbes as u32)
        .unwrap()
        .expect("the map places probes");
    (ReflectionProbesSection::from_bytes(&data).unwrap(), notes)
}

/// The probes the log marks approximate, by index, each line naming a
/// projected full-reach capture time.
fn marked(logs: &LogCapture) -> BTreeSet<usize> {
    logs.records()
        .into_iter()
        .filter(|record| record.level == Level::Info && record.message.contains("): approximate,"))
        .map(|record| {
            assert!(
                record.message.contains("full-reach capture est. "),
                "{}",
                record.message
            );
            record
                .message
                .split("probe ")
                .nth(1)
                .and_then(|rest| rest.split(' ').next())
                .and_then(|index| index.parse().ok())
                .expect("a probe index")
        })
        .collect()
}

/// Whether some supersample of `full` read a surface past `reach`.
fn past(full: &TexelNote, reach: f32) -> bool {
    full.reads.iter().any(|&read| read > reach)
}

#[test]
#[ignore = "heavy, a few minutes (two builds of a glossy map); see the file header for the run command"]
fn clipped_glossy_capture_differs_only_past_reach() {
    let root = tempfile::tempdir().unwrap();
    let map = scratch_content(root.path(), MAP);
    let started = Instant::now();
    let (high, high_notes) = build(root.path(), &map, "high", &["--bake-fidelity", "high"]);
    let high_s = started.elapsed().as_secs_f32();
    let logs = LogCapture::start();
    let (low, low_notes) = build(
        root.path(),
        &map,
        "low",
        &["--reflection-probe-reach", REACH],
    );
    let low_s = started.elapsed().as_secs_f32() - high_s;
    let marked = marked(&logs);

    assert_eq!(low.probes.len(), high.probes.len());
    let dimension = low.tile_dimension;
    let interior = (dimension - 2 * REFLECTION_PROBE_TILE_BORDER) as usize;
    let source = |x: u32, y: u32| {
        let [ix, iy] = irradiance_tile_source_texel(x, y, dimension, REFLECTION_PROBE_TILE_BORDER);
        iy as usize * interior + ix as usize
    };
    let colour = low.tiles.len() / low.probes.len();
    let distance = low.distances.len() / low.probes.len();
    let blocks = (dimension / 4) as usize;
    let (mut texels_past, mut differing, mut blocks_differing) = (0, 0, 0);
    let mut past_probes = BTreeSet::new();
    for p in 0..low.probes.len() {
        let reach = low_notes.reach[p].metres();
        let (full, clipped) = (&high_notes.notes[p], &low_notes.notes[p]);
        assert_eq!(full.len(), interior * interior);
        assert_eq!(clipped.len(), interior * interior);
        let is_past: Vec<bool> = full.iter().map(|note| past(note, reach)).collect();
        texels_past += is_past.iter().filter(|p| **p).count();
        if is_past.contains(&true) {
            past_probes.insert(p);
        }
        // Every clipped ray read a surface past the reach at full reach.
        for (t, (full, low)) in full.iter().zip(clipped).enumerate() {
            for s in 0..4 {
                if low.clipped[s] {
                    assert!(
                        full.reads[s] > reach,
                        "probe {p} texel {t} ray {s}: clipped, but full reach read {} within {reach}",
                        full.reads[s]
                    );
                }
            }
        }
        // The distance tile, texel by texel.
        let tile = |section: &ReflectionProbesSection| {
            section.distances[p * distance..(p + 1) * distance].to_vec()
        };
        let (low_tile, high_tile) = (tile(&low), tile(&high));
        for y in 0..dimension {
            for x in 0..dimension {
                let at = 2 * (y * dimension + x) as usize;
                if low_tile[at..at + 2] != high_tile[at..at + 2] {
                    differing += 1;
                    assert!(
                        is_past[source(x, y)],
                        "probe {p}: distance texel ({x}, {y}) differs within reach {reach}"
                    );
                }
            }
        }
        // Colour mip 0, block by block: BC6H codes a block's texels
        // together, so a block differs only where one of its texels reads
        // past the reach.
        let chain = |section: &ReflectionProbesSection| {
            section.tiles[p * colour..p * colour + blocks * blocks * 16].to_vec()
        };
        let (low_chain, high_chain) = (chain(&low), chain(&high));
        for by in 0..blocks {
            for bx in 0..blocks {
                let at = 16 * (by * blocks + bx);
                if low_chain[at..at + 16] == high_chain[at..at + 16] {
                    continue;
                }
                blocks_differing += 1;
                let any_past = (0..16u32)
                    .any(|i| is_past[source(4 * bx as u32 + i % 4, 4 * by as u32 + i / 4)]);
                assert!(
                    any_past,
                    "probe {p}: colour block ({bx}, {by}) differs within reach {reach}"
                );
            }
        }
    }
    println!(
        "{MAP}: {} probe(s), {} read past their reach, {} marked approximate; {texels_past} \
         interior texel(s) past reach; {differing} distance texel(s) and {blocks_differing} mip-0 \
         block(s) differ; high build {high_s:.1} s, low build {low_s:.1} s",
        low.probes.len(),
        past_probes.len(),
        marked.len(),
    );
    assert!(!past_probes.is_empty(), "some probe sees past its reach");
    assert_eq!(
        marked, past_probes,
        "exactly the probes that read past their reach"
    );
}
