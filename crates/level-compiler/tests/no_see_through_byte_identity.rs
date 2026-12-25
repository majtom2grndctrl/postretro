//! Maps with no see-through texture compile byte-identical to the compiler
//! before see-through movers, but for the brush each mover face names.
//!
//! Opt-in: set `POSTRETRO_SEE_THROUGH_BASELINE_DIR` to a directory holding
//! `<map>.prl` for each map below, each compiled by the `prl-build` of
//! `144f68efc` from this checkout's `content/dev/maps/<map>.map` with exactly
//! [`FLAGS`], a `--baked-root` of its own (`<map>-baked/`; none for
//! `vault-test`, whose sidecars are not compared), and
//! `POSTRETRO_LIGHTMAP_REACH_VERIFY=1`. That commit draws, seals and lights
//! every mover as opaque, and already writes this compiler's layouts for
//! mover paths, triggers and light membership; an older one does not, so its
//! PRLs no longer compare. A data-script map needs that commit's
//! `scripts-build` beside its `prl-build`. Each test compiles one map the same
//! way with the current compiler and compares every section, and every sidecar
//! with the baseline's; filter by map name to run the maps in pieces. The
//! half-alpha test bakes its own small room with the baseline's compiler,
//! `bin/prl-build` in that directory.
//!
//! See: context/lib/build_pipeline.md §PRL section IDs

mod coloured_bounce_support;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::path::{Path, PathBuf};

use postretro_level_format::kinematic_geometry::KinematicGeometrySection;
use postretro_level_format::surface_class::{
    SURFACE_CLASS_VERSION, SurfaceClass, SurfaceClassSection,
};
use postretro_level_format::texture_names::TextureNamesSection;
use postretro_level_format::{SectionId, read_container, read_section_data};

use coloured_bounce_support::fixtures::{Appearance, box_brush, room_map};
use coloured_bounce_support::prl_build_support::{BuildDir, prl_build};
use coloured_bounce_support::{Bake, Fixture, current_compiler, sidecars, write_png};

const BASELINE_ENV: &str = "POSTRETRO_SEE_THROUGH_BASELINE_DIR";

/// Flags both compilers bake with, after `<map> -o <out> --baked-root <dir>`.
const FLAGS: [&str; 2] = ["--no-tui", "--no-cache"];

const SURFACE_CLASS: u32 = SectionId::SurfaceClass as u32;
const KINEMATIC_GEOMETRY: u32 = SectionId::KinematicGeometry as u32;
/// The mover layout the baseline writes, and the one that adds source brushes.
const MOVER_VERSIONS: [u16; 2] = [9, 10];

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

fn baseline_dir() -> PathBuf {
    let dir = std::env::var(BASELINE_ENV).unwrap_or_else(|_| {
        panic!(
            "set {BASELINE_ENV} to the PRLs from before see-through movers (see this file's header)"
        )
    });
    PathBuf::from(dir)
}

fn baseline(map: &str) -> PathBuf {
    let prl = baseline_dir().join(format!("{map}.prl"));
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

/// Whether `after` is `before` in the next mover layout: the version each
/// payload opens with, then the bytes of `before` in order, adding only one
/// `u32` per face.
fn only_source_brushes_added(before: &[u8], after: &[u8]) -> bool {
    let version = |payload: &[u8]| u16::from_le_bytes([payload[0], payload[1]]);
    let faces: usize = KinematicGeometrySection::from_bytes(after)
        .expect("mover geometry decodes")
        .movers
        .iter()
        .map(|mover| mover.face_meta.len())
        .sum();
    let mut left = after[2..].iter();
    [version(before), version(after)] == MOVER_VERSIONS
        && after.len() == before.len() + 4 * faces
        && before[2..].iter().all(|byte| left.any(|b| b == byte))
}

/// Every difference between the two bakes outside the movers' source brushes,
/// one line each.
fn differences(
    (header_before, before): &Sections,
    (header_after, after): &Sections,
) -> Vec<String> {
    let mut found = Vec::new();
    if header_before != header_after {
        found.push(format!("header version {header_before} -> {header_after}"));
    }
    let ids: BTreeSet<u32> = before.keys().chain(after.keys()).copied().collect();
    for id in ids {
        let name = SectionId::from_u32(id).map_or_else(|| id.to_string(), |s| format!("{s:?}"));
        match (before.get(&id), after.get(&id)) {
            (Some(_), None) => found.push(format!("{name}: dropped")),
            (None, Some(_)) => found.push(format!("{name}: added")),
            (Some((v0, p0)), Some((v1, p1)))
                if id == KINEMATIC_GEOMETRY
                    && [*v0, *v1] == MOVER_VERSIONS
                    && only_source_brushes_added(p0, p1) => {}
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
    let recorded = sidecars(&baseline_dir().join(format!("{map}-baked")));
    // `vault-test` was recorded without a root of its own.
    assert_eq!(
        recorded.is_empty(),
        map == "vault-test",
        "{map}: recorded sidecars"
    );
    let out = BuildDir::temp();
    let after = sections(&compile(map, out.path()));
    if !recorded.is_empty() {
        let baked = sidecars(&out.path().join(format!("{map}-baked")));
        println!("{map}: {} sidecars compared", recorded.len());
        assert!(
            baked.keys().eq(recorded.keys()),
            "{map}: sidecar keys {:?} -> {:?}",
            recorded.keys(),
            baked.keys()
        );
        for (name, bytes) in &recorded {
            assert!(baked[name] == *bytes, "{map}: sidecar {name} differs");
        }
    }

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

/// The current compiler against the baseline's on a room with one brush whose
/// diffuse holds a single texel of the lowest alpha still solid, then of the
/// highest that is a hole.
#[test]
#[ignore = "opt-in comparison: set POSTRETRO_SEE_THROUGH_BASELINE_DIR to a directory with the prl-build from before see-through movers"]
fn one_texel_at_half_alpha_compiles_as_before_and_one_under_it_is_a_hole() {
    const PLATE: &str = "bounce/plate";
    let before = baseline_dir().join(format!("bin/prl-build{}", std::env::consts::EXE_SUFFIX));
    assert!(
        before.is_file(),
        "no baseline compiler {}",
        before.display()
    );
    let plate = box_brush([40, -32, 0], [48, 32, 64], PLATE);
    let map = room_map(Appearance::RedWall, true, false).replacen(
        "\"classname\" \"worldspawn\"\n",
        &format!("\"classname\" \"worldspawn\"\n{plate}\n"),
        1,
    );
    let fixture = Fixture::new(&map, true);
    let paint = |alpha: u8| {
        write_png(&fixture.texture("plate"), |texel| {
            [120, 90, 60, if texel == 37 { alpha } else { 255 }]
        });
    };
    let bake = |compiler: &Path, label: &str| -> Bake {
        fixture.bake(compiler, label, "info", &["--no-cache"])
    };
    let classes = |bake: &Bake| {
        SurfaceClassSection::from_bytes(bake.section(SectionId::SurfaceClass))
            .unwrap()
            .textures
    };

    paint(128);
    let old = bake(&before, "solid-before");
    let new = bake(&current_compiler(), "solid");
    assert!(
        classes(&new)
            .iter()
            .all(|surface| !surface.is_see_through())
    );
    assert!(new.sections.keys().eq(old.sections.keys()));
    for (id, bytes) in &old.sections {
        assert!(new.sections[id] == *bytes, "section {id} differs");
    }
    assert!(new.sidecars == old.sidecars, "sidecar keys and bytes");

    paint(127);
    let holed = bake(&current_compiler(), "holed");
    let plate = holed.names().iter().position(|name| name == PLATE).unwrap();
    for (index, surface) in classes(&holed).iter().enumerate() {
        let wanted = match index == plate {
            true => SurfaceClass::Cutout,
            false => SurfaceClass::Opaque,
        };
        assert_eq!(surface.class(), wanted);
    }
    let line = format!("{PLATE}: cutout, from alpha holes");
    assert!(holed.log.contains(&line), "{}", holed.log);
    assert!(
        new.sections
            .iter()
            .any(|(id, bytes)| *id != SURFACE_CLASS && holed.sections.get(id) != Some(bytes)),
        "the see-through brush leaves the solid bake"
    );
}

macro_rules! byte_identity {
    ($($test:ident => $map:literal,)*) => {$(
        #[test]
        #[ignore = "opt-in comparison: set POSTRETRO_SEE_THROUGH_BASELINE_DIR to PRLs from before see-through movers"]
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
