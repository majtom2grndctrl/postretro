//! The map-tooling markers `map_region` and `map_note` are dropped by the
//! compiler: a map carrying them compiles to the bytes of the same map
//! without them.
//! See: context/lib/build_pipeline.md §Custom FGD

mod prl_build_support;

use std::path::{Path, PathBuf};

use prl_build_support::{fixture_dir, prl_build};

const TEXTURE: &str = "50-free-textures/concrete_stone_021";
/// A texture no other brush uses, so a region side reaching any texture table
/// would show.
const REGION_TEXTURE: &str = "test/region_marker";

fn box_brush(min: [i32; 3], max: [i32; 3], texture: &str) -> String {
    let ([x0, y0, z0], [x1, y1, z1]) = (min, max);
    format!(
        "{{\n\
         ( {x0} 0 0 ) ( {x0} 1 0 ) ( {x0} 0 1 ) {texture} 0 0 0 1 1\n\
         ( {x1} 0 0 ) ( {x1} 0 1 ) ( {x1} 1 0 ) {texture} 0 0 0 1 1\n\
         ( 0 {y0} 0 ) ( 0 {y0} 1 ) ( 1 {y0} 0 ) {texture} 0 0 0 1 1\n\
         ( 0 {y1} 0 ) ( 1 {y1} 0 ) ( 0 {y1} 1 ) {texture} 0 0 0 1 1\n\
         ( 0 0 {z0} ) ( 1 0 {z0} ) ( 0 1 {z0} ) {texture} 0 0 0 1 1\n\
         ( 0 0 {z1} ) ( 0 1 {z1} ) ( 1 0 {z1} ) {texture} 0 0 0 1 1\n\
         }}"
    )
}

/// Two sealed rooms joined by a doorway in a wall at x = 0, as worldspawn.
fn worldspawn() -> String {
    let brushes = [
        box_brush([-272, -144, -16], [272, 144, 0], TEXTURE),
        box_brush([-272, -144, 128], [272, 144, 144], TEXTURE),
        box_brush([-272, -144, 0], [-256, 144, 128], TEXTURE),
        box_brush([256, -144, 0], [272, 144, 128], TEXTURE),
        box_brush([-256, -144, 0], [256, -128, 128], TEXTURE),
        box_brush([-256, 128, 0], [256, 144, 128], TEXTURE),
        box_brush([-16, -128, 0], [16, -32, 128], TEXTURE),
        box_brush([-16, 32, 0], [16, 128, 128], TEXTURE),
        box_brush([-16, -32, 96], [16, 32, 128], TEXTURE),
    ];
    format!(
        "{{\n\"classname\" \"worldspawn\"\n{}\n}}",
        brushes.join("\n")
    )
}

/// A spawn, a light in each room and a trigger in the west room.
fn gameplay() -> Vec<String> {
    let light = |x: i32| {
        format!(
            "{{\n\"classname\" \"light\"\n\"origin\" \"{x} 0 64\"\n\"light\" \"300\"\n\
             \"_falloff_range\" \"320\"\n\"_light_size\" \"0\"\n}}"
        )
    };
    vec![
        "{\n\"classname\" \"player_spawn\"\n\"origin\" \"-128 0 32\"\n}".to_string(),
        light(-128),
        light(128),
        format!(
            "{{\n\"classname\" \"trigger_volume\"\n\"on_fire\" \"ring\"\n{}\n}}",
            box_brush([-224, -96, 0], [-160, -32, 64], TEXTURE)
        ),
    ]
}

/// A fluid pool through the doorway. Its records carry its entity index.
fn pool() -> String {
    format!(
        "{{\n\"classname\" \"fluid_volume\"\n\"fluid\" \"water\"\n{}\n}}",
        box_brush([-64, -48, 0], [64, 48, 80], TEXTURE)
    )
}

/// A locked two-brush region filling the west room and reaching through its
/// walls, floor and the doorway; a region nested in it; and two notes, one
/// inside solid.
fn markers() -> Vec<String> {
    vec![
        format!(
            "{{\n\"classname\" \"map_region\"\n\"name\" \"west_room\"\n\"locked\" \"1\"\n{}\n{}\n}}",
            box_brush([-280, -160, -32], [0, 160, 160], REGION_TEXTURE),
            box_brush([0, -40, -8], [48, 40, 104], REGION_TEXTURE),
        ),
        format!(
            "{{\n\"classname\" \"map_region\"\n\"name\" \"west_corner\"\n{}\n}}",
            box_brush([-256, -128, 0], [-192, -64, 128], REGION_TEXTURE),
        ),
        "{\n\"classname\" \"map_note\"\n\"origin\" \"-128 64 48\"\n\
         \"text\" \"widen this doorway\"\n}"
            .to_string(),
        "{\n\"classname\" \"map_note\"\n\"origin\" \"0 -80 64\"\n\"text\" \"in the wall\"\n}"
            .to_string(),
    ]
}

fn map_text(entities: &[Vec<String>]) -> String {
    let mut all = vec![worldspawn()];
    all.extend(entities.iter().flatten().cloned());
    all.join("\n")
}

/// The compiled PRL's bytes. Fails on a build error or on any log line at
/// `warn` or above that names a marker.
fn compile(dir: &Path, name: &str, map_text: &str) -> Vec<u8> {
    let input: PathBuf = dir.join("maps").join(format!("{name}.map"));
    let output_path = dir.join(format!("{name}.prl"));
    std::fs::create_dir_all(dir.join("maps")).expect("create maps directory");
    std::fs::write(&input, format!("{map_text}\n")).expect("write fixture map");
    let output = prl_build()
        .env("RUST_LOG", "warn")
        .arg(&input)
        .arg("-o")
        .arg(&output_path)
        .arg("--no-cache")
        .arg("--no-tui")
        .arg("--sh-probe-spacing")
        .arg("4")
        .arg("--lightmap-density")
        .arg("0.25")
        .output()
        .expect("spawn prl-build");
    let logs = format!(
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        output.status.success(),
        "prl-build failed for {name}\n{logs}"
    );
    assert!(
        !logs.contains("map_region") && !logs.contains("map_note"),
        "prl-build reported a marker for {name}\n{logs}"
    );
    std::fs::read(&output_path).expect("read compiled PRL")
}

// Markers after every other entity: no entity index moves, so the whole file
// matches, the fluid's index-carrying records included.
#[test]
fn trailing_markers_compile_to_the_same_bytes() {
    let dir = fixture_dir("trailing");
    let without = compile(&dir, "plain", &map_text(&[gameplay(), vec![pool()]]));
    let with = compile(
        &dir,
        "marked",
        &map_text(&[gameplay(), vec![pool()], markers()]),
    );
    assert!(with == without, "markers changed the compiled level");
}

// Markers ahead of the lights, spawn and trigger: those records carry no
// entity index, so the whole file still matches.
#[test]
fn leading_markers_compile_to_the_same_bytes() {
    let dir = fixture_dir("leading");
    let without = compile(&dir, "plain", &map_text(&[gameplay()]));
    let with = compile(&dir, "marked", &map_text(&[markers(), gameplay()]));
    assert!(with == without, "markers changed the compiled level");
}
