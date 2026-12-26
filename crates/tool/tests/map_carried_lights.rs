//! The mover each light rides in a level the built `prl-build` makes, held
//! against `carried-lights.tsv`, which the tool's own rule is tested on
//! (`map::carried_lights`). A process test, since it runs the compiler.
//!
//! See: context/lib/testing_guide.md

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

use postretro_level_format::alpha_lights::AlphaLightsSection;
use postretro_level_format::kinematic_geometry::KinematicGeometrySection;
use postretro_level_format::{SectionId, read_container, read_section_data};

mod support;

/// Quake units to engine metres.
const SCALE: f64 = 0.0254;

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/map")
        .join(name)
}

/// Each light that rides by its height, which no two share, and its mover's
/// place among the map's movers.
fn expected() -> BTreeMap<i64, u32> {
    let table = std::fs::read_to_string(fixture("carried-lights.tsv")).expect("the table");
    table
        .lines()
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| {
            let mut cells = line.split('\t');
            let height = cells.next()?.split(' ').nth(2)?.parse().ok()?;
            Some((height, cells.next()?.parse().ok()?))
        })
        .collect()
}

#[test]
fn the_compiled_level_binds_the_lights_the_tool_says_it_does() {
    let folder = tempfile::tempdir().expect("a temp dir");
    let map = folder.path().join("carried-lights.map");
    std::fs::copy(fixture("carried-lights.map"), &map).expect("the map copies");
    let output = Command::new(support::prl_build())
        .arg(&map)
        .args([
            "--no-tui",
            "--lightmap-density",
            "0.5",
            "--sh-probe-spacing",
            "4",
        ])
        .current_dir(folder.path())
        .output()
        .expect("prl-build runs");
    assert!(
        output.status.success(),
        "the map compiles\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let level = std::fs::read(map.with_extension("prl")).expect("the level reads");
    let mut cursor = std::io::Cursor::new(level.as_slice());
    let meta = read_container(&mut cursor).expect("a level");
    let mut section = |id: SectionId| {
        read_section_data(&mut cursor, &meta, id as u32)
            .expect("the section reads")
            .expect("the level holds the section")
    };
    let lights = AlphaLightsSection::from_bytes(&section(SectionId::AlphaLights)).expect("lights");
    let movers = KinematicGeometrySection::from_bytes(&section(SectionId::KinematicGeometry))
        .expect("movers");
    let mut bound = BTreeMap::new();
    for (place, mover) in movers.movers.iter().enumerate() {
        for member in &mover.carried_lights {
            let light = &lights.lights[member.alpha_light_index as usize];
            let height = (f64::from(light.origin[1] as f32) / SCALE).round() as i64;
            bound.insert(height, place as u32);
        }
    }
    assert_eq!(bound, expected());
    assert!(!bound.is_empty());
}
