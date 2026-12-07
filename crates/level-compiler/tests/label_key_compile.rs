//! The `label` key names an entity for map tooling. It is editor vocabulary,
//! like `_tb_*`: the compiler drops it, so a labelled map compiles to the
//! same bytes as the map without labels.
//! See: context/lib/build_pipeline.md §Custom FGD, §Source-format neutrality

mod prl_build_support;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::path::{Path, PathBuf};

use postretro_level_format::{SectionId, read_container, read_section_data};

use prl_build_support::{fixture_dir, prl_build};

const TEXTURE: &str = "50-free-textures/concrete_stone_021";

/// Every label value starts with this, so a log line naming one shows.
const LABEL_PREFIX: &str = "tooling-";

fn box_brush(min: [i32; 3], max: [i32; 3]) -> String {
    let ([x0, y0, z0], [x1, y1, z1]) = (min, max);
    format!(
        "{{\n\
         ( {x0} 0 0 ) ( {x0} 1 0 ) ( {x0} 0 1 ) {TEXTURE} 0 0 0 1 1\n\
         ( {x1} 0 0 ) ( {x1} 0 1 ) ( {x1} 1 0 ) {TEXTURE} 0 0 0 1 1\n\
         ( 0 {y0} 0 ) ( 0 {y0} 1 ) ( 1 {y0} 0 ) {TEXTURE} 0 0 0 1 1\n\
         ( 0 {y1} 0 ) ( 1 {y1} 0 ) ( 0 {y1} 1 ) {TEXTURE} 0 0 0 1 1\n\
         ( 0 0 {z0} ) ( 1 0 {z0} ) ( 0 1 {z0} ) {TEXTURE} 0 0 0 1 1\n\
         ( 0 0 {z1} ) ( 0 1 {z1} ) ( 1 0 {z1} ) {TEXTURE} 0 0 0 1 1\n\
         }}"
    )
}

/// Two sealed rooms joined by a doorway in a wall at x = 0, as worldspawn.
fn worldspawn() -> String {
    let brushes = [
        box_brush([-272, -144, -16], [272, 144, 0]),
        box_brush([-272, -144, 128], [272, 144, 144]),
        box_brush([-272, -144, 0], [-256, 144, 128]),
        box_brush([256, -144, 0], [272, 144, 128]),
        box_brush([-256, -144, 0], [256, -128, 128]),
        box_brush([-256, 128, 0], [256, 144, 128]),
        box_brush([-16, -128, 0], [16, -32, 128]),
        box_brush([-16, 32, 0], [16, 128, 128]),
        box_brush([-16, -32, 96], [16, 32, 128]),
    ];
    format!(
        "{{\n\"classname\" \"worldspawn\"\n{}\n}}",
        brushes.join("\n")
    )
}

/// How each entity's extra key line is chosen.
#[derive(Clone, Copy)]
enum Extra {
    /// No extra key.
    None,
    /// A `label` on every entity.
    Labels,
    /// A key the compiler keeps, on the spawn alone.
    SpawnKey,
}

/// Point and brush entities, each given `extra`'s key line. The spawn and
/// the teleporter's companion are map entities: their keys reach the
/// map-entity section.
fn entities(extra: Extra) -> Vec<String> {
    let label = |name: &str| match extra {
        Extra::Labels => format!("\"label\" \"{LABEL_PREFIX}{name}\"\n"),
        Extra::None | Extra::SpawnKey => String::new(),
    };
    let spawn_key = match extra {
        Extra::SpawnKey => "\"spawn_note\" \"arrival\"\n".to_string(),
        Extra::None | Extra::Labels => label("arrival"),
    };
    let light = |x: i32, name: &str| {
        format!(
            "{{\n\"classname\" \"light\"\n{}\"origin\" \"{x} 0 64\"\n\"light\" \"300\"\n\
             \"_falloff_range\" \"320\"\n\"_light_size\" \"0\"\n}}",
            label(name)
        )
    };
    vec![
        format!("{{\n\"classname\" \"player_spawn\"\n{spawn_key}\"origin\" \"-128 0 32\"\n}}"),
        light(-128, "west_lamp"),
        light(128, "east_lamp"),
        format!(
            "{{\n\"classname\" \"trigger_volume\"\n{}\"on_fire\" \"ring\"\n{}\n}}",
            label("ring_trigger"),
            box_brush([-224, -96, 0], [-160, -32, 64])
        ),
        format!(
            "{{\n\"classname\" \"fluid_volume\"\n{}\"fluid\" \"water\"\n{}\n}}",
            label("pool"),
            box_brush([-64, -48, 0], [64, 48, 80])
        ),
        format!(
            "{{\n\"classname\" \"func_group\"\n{}{}\n}}",
            label("crate"),
            box_brush([160, -112, 0], [208, -64, 48])
        ),
        format!(
            "{{\n\"classname\" \"trigger_teleport\"\n{}\"target\" \"out\"\n{}\n}}",
            label("west_pad"),
            box_brush([-200, 64, 0], [-168, 112, 64])
        ),
        format!(
            "{{\n\"classname\" \"teleport_destination\"\n{}\"name\" \"out\"\n\
             \"origin\" \"128 64 32\"\n\"angles\" \"0 0 0\"\n}}",
            label("east_arrival")
        ),
    ]
}

fn map_text(extra: Extra) -> String {
    let mut all = vec![worldspawn()];
    all.extend(entities(extra));
    all.join("\n")
}

/// Every section payload of a compiled PRL, keyed by section id.
fn sections(prl: &[u8]) -> BTreeMap<u32, Vec<u8>> {
    let mut cursor = Cursor::new(prl);
    let metadata = read_container(&mut cursor).expect("read PRL container");
    metadata
        .sections
        .iter()
        .map(|entry| {
            let payload = read_section_data(&mut cursor, &metadata, entry.section_id)
                .expect("read section")
                .expect("listed section present");
            (entry.section_id, payload)
        })
        .collect()
}

/// The compiled PRL's bytes. Fails on a build error or on any log line at
/// `warn` or above that names a label.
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
        !logs.contains(LABEL_PREFIX),
        "prl-build reported a label for {name}\n{logs}"
    );
    std::fs::read(&output_path).expect("read compiled PRL")
}

#[test]
fn label_keys_compile_to_the_same_bytes() {
    let dir = fixture_dir("labels");
    let without = compile(&dir, "plain", &map_text(Extra::None));
    let with = compile(&dir, "labelled", &map_text(Extra::Labels));
    assert!(with == without, "labels changed the compiled level");
}

// The control that makes the comparison above mean something: a key the
// compiler keeps, on the spawn, changes the map-entity section and nothing
// else. A `label` in its place changes nothing.
#[test]
fn a_kept_spawn_key_changes_only_the_map_entity_section() {
    let dir = fixture_dir("spawn_key");
    let without = sections(&compile(&dir, "plain", &map_text(Extra::None)));
    let with = sections(&compile(&dir, "keyed", &map_text(Extra::SpawnKey)));
    let changed: Vec<u32> = without
        .keys()
        .chain(with.keys())
        .filter(|id| without.get(id) != with.get(id))
        .copied()
        .collect::<BTreeSet<u32>>()
        .into_iter()
        .collect();
    assert_eq!(changed, [SectionId::MapEntity as u32]);
}
