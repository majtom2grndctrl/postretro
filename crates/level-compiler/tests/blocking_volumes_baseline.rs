//! Maps with no blocking volume compile byte-identical to the compiler before
//! blocking volumes landed.
//!
//! Opt-in: set `POSTRETRO_BLOCKING_VOLUMES_BASELINE_DIR` to a directory holding
//! `<map>.prl` for each map in [`MAPS`], made by the `prl-build` of commit
//! `fae7049b`, main's last without them, with that commit's `scripts-build`
//! beside it
//! (`cargo build -p postretro-level-compiler -p postretro-script-compiler --bins`
//! in a worktree of it). Bake the maps of *this* checkout, by absolute path: a
//! PRL records where its level script was read from. For each map:
//!
//! ```text
//! POSTRETRO_LIGHTMAP_REACH_VERIFY=1 <fae7049b worktree>/target/debug/prl-build \
//!     <this checkout>/content/dev/maps/<map>.map -o <dir>/<map>.prl \
//!     --baked-root <dir>/<map>-baked --no-tui --no-cache \
//!     --sh-probe-spacing 4 --lightmap-density 0.25
//! ```
//!
//! This test compiles each map the same way with the current compiler and
//! compares every section.
//!
//! See: context/lib/build_pipeline.md §PRL section IDs (BlockingVolumes, id 66)

mod prl_build_support;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::path::{Path, PathBuf};

use postretro_level_format::{SectionId, read_container, read_section_data};

use prl_build_support::{BuildDir, prl_build};

const BASELINE_ENV: &str = "POSTRETRO_BLOCKING_VOLUMES_BASELINE_DIR";

/// Flags both compilers bake with, after `<map> -o <out> --baked-root <dir>`.
/// Coarse, to keep the bakes short.
const FLAGS: [&str; 6] = [
    "--no-tui",
    "--no-cache",
    "--sh-probe-spacing",
    "4",
    "--lightmap-density",
    "0.25",
];

const MAPS: [&str; 6] = [
    // Two movers and a fluid volume.
    "vault-test",
    // Placed enemies and four movers, one a lift between floors, so the navmesh
    // links across it.
    "enemy-movers",
    // An enemy spawner, a trigger and a level script the build compiles.
    "closet-reveal",
    // Classic and seamless teleporters, whose brushes parse as a volume's do.
    "teleporters-luau",
    // A level seam and its landmark, the other brushes that parse so.
    "seam-pair-a",
    // Fluid, fog and a mover that changes the light around it.
    "mover-closet",
];

fn map_source(map: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root")
        .join(format!("content/dev/maps/{map}.map"))
}

/// Each section's table version and payload, by id, and the header version.
fn sections(prl: &Path) -> (u16, BTreeMap<u32, (u16, Vec<u8>)>) {
    let bytes = std::fs::read(prl).unwrap_or_else(|e| panic!("read {}: {e}", prl.display()));
    let mut cursor = Cursor::new(bytes);
    let meta = read_container(&mut cursor).expect("read_container");
    let sections = meta
        .sections
        .iter()
        .map(|entry| {
            let payload = read_section_data(&mut cursor, &meta, entry.section_id)
                .expect("read section")
                .expect("listed section present");
            (entry.section_id, (entry.version, payload))
        })
        .collect();
    (meta.header.version, sections)
}

fn compile(map: &str, out_dir: &Path) -> PathBuf {
    let input = map_source(map);
    let source = std::fs::read_to_string(&input).expect("map source");
    assert!(
        !source.contains("blocking_volume"),
        "{map} has a blocking volume"
    );
    let output = out_dir.join(format!("{map}.prl"));
    let run = prl_build()
        .arg(&input)
        .arg("-o")
        .arg(&output)
        .arg("--baked-root")
        .arg(out_dir.join(format!("{map}-baked")))
        .args(FLAGS)
        .output()
        .expect("spawn prl-build");
    assert!(
        run.status.success(),
        "prl-build {map} failed:\n{}{}",
        String::from_utf8_lossy(&run.stdout),
        String::from_utf8_lossy(&run.stderr)
    );
    output
}

/// Every difference between the baseline and current bakes of one map.
fn differences(before: &Path, after: &Path) -> Vec<String> {
    let (header_before, before) = sections(before);
    let (header_after, after) = sections(after);
    let mut found = Vec::new();
    if header_before != header_after {
        found.push(format!("header version {header_before} -> {header_after}"));
    }
    let ids: BTreeSet<u32> = before.keys().chain(after.keys()).copied().collect();
    for id in ids {
        let name = SectionId::from_u32(id).map_or_else(|| id.to_string(), |s| format!("{s:?}"));
        match (before.get(&id), after.get(&id)) {
            (before, after) if before == after => {}
            (Some((v0, p0)), Some((v1, p1))) => found.push(format!(
                "{name}: version {v0} -> {v1}, {} -> {} bytes",
                p0.len(),
                p1.len()
            )),
            (Some(_), None) => found.push(format!("{name}: dropped")),
            _ => found.push(format!("{name}: added")),
        }
    }
    found
}

#[test]
#[ignore = "opt-in comparison: set POSTRETRO_BLOCKING_VOLUMES_BASELINE_DIR to PRLs from the compiler at fae7049b; minutes of bakes"]
fn maps_without_blocking_volumes_match_the_compiler_before_them() {
    let baseline = PathBuf::from(std::env::var(BASELINE_ENV).unwrap_or_else(|_| {
        panic!("set {BASELINE_ENV} to the fae7049b PRLs (see this file's header)")
    }));
    for map in MAPS {
        let before = baseline.join(format!("{map}.prl"));
        assert!(before.exists(), "no baseline at {}", before.display());
    }
    let out = BuildDir::temp();
    let mut failures = Vec::new();
    for map in MAPS {
        let after = compile(map, out.path());
        let found = differences(&baseline.join(format!("{map}.prl")), &after);
        println!("{map}: {found:?}");
        if !found.is_empty() {
            failures.push(format!("{map}: {found:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
