//! Maps with no see-through texture compile byte-identical to the compiler
//! before see-through surfaces, but for the new, all-zero SurfaceClass table.
//!
//! Opt-in: set `POSTRETRO_SEE_THROUGH_BASELINE_DIR` to a directory holding
//! `<map>.prl` for each map below, each compiled by the `prl-build` before
//! see-through surfaces (engine source `c611cd973`) from
//! `content/dev/maps/<map>.map` with exactly [`FLAGS`], a `--baked-root` of
//! its own, and `POSTRETRO_LIGHTMAP_REACH_VERIFY=1`. A data-script map needs
//! that commit's `scripts-build` beside its `prl-build`. Each test compiles
//! one map the same way with the current compiler and compares every section;
//! filter by map name to run the maps in pieces.
//!
//! See: context/lib/build_pipeline.md §PRL section IDs

mod prl_build_support;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::path::{Path, PathBuf};

use postretro_level_format::surface_class::{SURFACE_CLASS_VERSION, SurfaceClassSection};
use postretro_level_format::texture_names::TextureNamesSection;
use postretro_level_format::{SectionId, read_container, read_section_data};

use prl_build_support::{BuildDir, prl_build};

const BASELINE_ENV: &str = "POSTRETRO_SEE_THROUGH_BASELINE_DIR";

/// Flags both compilers bake with, after `<map> -o <out> --baked-root <dir>`.
const FLAGS: [&str; 2] = ["--no-tui", "--no-cache"];

const SURFACE_CLASS: u32 = SectionId::SurfaceClass as u32;

/// Each section's table version and payload, by id, and the header version.
type Sections = (u16, BTreeMap<u32, (u16, Vec<u8>)>);

fn sections(prl: &Path) -> Sections {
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

fn baseline(map: &str) -> PathBuf {
    let dir = std::env::var(BASELINE_ENV).unwrap_or_else(|_| {
        panic!("set {BASELINE_ENV} to the PRLs from before see-through surfaces (see this file's header)")
    });
    let prl = PathBuf::from(dir).join(format!("{map}.prl"));
    assert!(prl.is_file(), "no baseline for {map} at {}", prl.display());
    prl
}

fn compile(map: &str, out_dir: &Path) -> PathBuf {
    let input = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(format!("content/dev/maps/{map}.map"));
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

/// Every difference between the two bakes outside the SurfaceClass table, one
/// line each.
fn differences(
    (header_before, before): &Sections,
    (header_after, after): &Sections,
) -> Vec<String> {
    let mut found = Vec::new();
    if header_before != header_after {
        found.push(format!("header version {header_before} -> {header_after}"));
    }
    let ids: BTreeSet<u32> = before.keys().chain(after.keys()).copied().collect();
    for id in ids.into_iter().filter(|&id| id != SURFACE_CLASS) {
        let name = SectionId::from_u32(id).map_or_else(|| id.to_string(), |s| format!("{s:?}"));
        match (before.get(&id), after.get(&id)) {
            (Some(_), None) => found.push(format!("{name}: dropped")),
            (None, Some(_)) => found.push(format!("{name}: added")),
            (Some((v0, p0)), Some((v1, p1))) => {
                if v0 != v1 {
                    found.push(format!("{name}: table version {v0} -> {v1}"));
                }
                if p0 != p1 {
                    let at = p0.iter().zip(p1).position(|(a, b)| a != b);
                    found.push(format!(
                        "{name}: payload differs ({} -> {} bytes, first at {at:?})",
                        p0.len(),
                        p1.len()
                    ));
                }
            }
            (None, None) => unreachable!("the id came from one of the two"),
        }
    }
    found
}

fn assert_byte_identical(map: &str) {
    let before = sections(&baseline(map));
    assert!(
        !before.1.contains_key(&SURFACE_CLASS),
        "{map}: the baseline already has a SurfaceClass table"
    );
    let out = BuildDir::temp();
    let after = sections(&compile(map, out.path()));

    let found = differences(&before, &after);
    println!("{map}: {} sections compared, {found:?}", before.1.len());
    assert!(
        found.is_empty(),
        "{map} differs from its baseline:\n{}",
        found.join("\n")
    );

    let (version, table) = &after.1[&SURFACE_CLASS];
    assert_eq!(*version, SURFACE_CLASS_VERSION);
    let names = &after.1[&(SectionId::TextureNames as u32)].1;
    let names = TextureNamesSection::from_bytes(names).expect("texture names decode");
    assert_eq!(
        *table,
        SurfaceClassSection::opaque(names.names.len()).to_bytes(),
        "{map}: every texture is opaque"
    );
    // The entries follow the version word and the count.
    assert!(table[6..].iter().all(|&byte| byte == 0));
}

macro_rules! byte_identity {
    ($($test:ident => $map:literal,)*) => {$(
        #[test]
        #[ignore = "opt-in comparison: set POSTRETRO_SEE_THROUGH_BASELINE_DIR to PRLs from before see-through surfaces"]
        fn $test() {
            assert_byte_identical($map);
        }
    )*};
}

byte_identity! {
    mover_closet_matches_its_baseline => "mover-closet",
    gate_heavily_lit_matches_its_baseline => "gate-heavily-lit",
    sdf_shadow_test_matches_its_baseline => "sdf-shadow-test",
    reflection_probes_test_matches_its_baseline => "reflection-probes-test",
    emissive_volumes_demo_matches_its_baseline => "emissive-volumes-demo",
    shadowmask_groups_capture_matches_its_baseline => "shadowmask-groups-capture",
    teleporters_matches_its_baseline => "teleporters",
    vault_test_matches_its_baseline => "vault-test",
}
