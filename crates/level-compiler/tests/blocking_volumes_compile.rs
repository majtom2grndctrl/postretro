//! Blocking volumes stop bodies and are unknown to every bake: a volume adds
//! its own section, seals nothing, and bad authoring fails the build by name.
//! See: context/lib/entity_model.md §7 (Blocking Volumes) · context/lib/build_pipeline.md §PRL section IDs

mod prl_build_support;

use std::collections::{BTreeMap, BTreeSet};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Output;

use postretro_level_format::blocking_volumes::{BlockedBodies, BlockingVolumesSection};
use postretro_level_format::environment_volumes::EnvironmentBrush;
use postretro_level_format::{SectionId, read_container, read_section_data};

use prl_build_support::{BuildDir, prl_build};

const TEXTURE: &str = "50-free-textures/concrete_stone_021";
/// Quake map units to engine metres.
const UNIT: f32 = 0.0254;

const BLOCKING_VOLUMES: u32 = SectionId::BlockingVolumes as u32;

/// The one section besides the volumes' own that a volume stopping NPCs may
/// change: ground routes go round it. A volume that stops only players may not.
const NPC_VOLUMES_MAY_CHANGE: u32 = SectionId::NavMesh as u32;

type Box3 = ([i32; 3], [i32; 3]);

fn box_brush((min, max): Box3) -> String {
    let ([x0, y0, z0], [x1, y1, z1]) = (min, max);
    format!(
        "{{\n\
         ( {x0} 0 0 ) ( {x0} 1 0 ) ( {x0} 0 1 ) {TEXTURE} 0 0 0 1 1\n\
         ( {x1} 0 0 ) ( {x1} 0 1 ) ( {x1} 1 0 ) {TEXTURE} 0 0 0 1 1\n\
         ( 0 {y0} 0 ) ( 0 {y0} 1 ) ( 1 {y0} 0 ) {TEXTURE} 0 0 0 1 1\n\
         ( 0 {y1} 0 ) ( 1 {y1} 0 ) ( 0 {y1} 1 ) {TEXTURE} 0 0 0 1 1\n\
         ( 0 0 {z0} ) ( 1 0 {z0} ) ( 0 1 {z0} ) {TEXTURE} 0 0 0 1 1\n\
         ( 0 0 {z1} ) ( 0 1 {z1} ) ( 1 0 {z1} ) {TEXTURE} 0 0 0 1 1\n\
         }}\n"
    )
}

/// One entity: its key-value pairs, then its brushes.
fn entity(classname: &str, keys: &[(&str, &str)], brushes: &[Box3]) -> String {
    let keys: String = keys
        .iter()
        .map(|(key, value)| format!("\"{key}\" \"{value}\"\n"))
        .collect();
    let brushes: String = brushes.iter().copied().map(box_brush).collect();
    format!("{{\n\"classname\" \"{classname}\"\n{keys}{brushes}}}\n")
}

/// Two sealed rooms joined by a doorway in a wall at x = 0.
fn worldspawn() -> String {
    entity(
        "worldspawn",
        &[],
        &[
            ([-272, -144, -16], [272, 144, 0]),
            ([-272, -144, 128], [272, 144, 144]),
            ([-272, -144, 0], [-256, 144, 128]),
            ([256, -144, 0], [272, 144, 128]),
            ([-256, -144, 0], [256, -128, 128]),
            ([-256, 128, 0], [256, 144, 128]),
            ([-16, -128, 0], [16, -32, 128]),
            ([-16, 32, 0], [16, 128, 128]),
            ([-16, -32, 96], [16, 32, 128]),
        ],
    )
}

fn player_spawn() -> String {
    entity("player_spawn", &[("origin", "-128 0 32")], &[])
}

/// Both rooms with something in them for each bake to read: two lights, brush
/// detail, a trigger, a mover, a spawner and an environment volume. `middle`
/// goes ahead of all of them but the environment volume, `last` after them.
fn furnished_map(middle: &[String], last: &[String]) -> String {
    let light = |origin: &str, shadows: &str| {
        entity(
            "light",
            &[
                ("origin", origin),
                ("light", "300"),
                ("_falloff_range", "320"),
                ("_light_size", "0"),
                ("_shadow_type", shadows),
            ],
            &[],
        )
    };
    let waypoint = |name: &str, next: &str, origin: &str| {
        entity(
            "kinematic_waypoint",
            &[("name", name), ("next", next), ("origin", origin)],
            &[],
        )
    };
    let mut map = vec![
        worldspawn(),
        // An environment volume's record holds its entity's place in the file,
        // which any entity inserted ahead of it would move.
        entity(
            "push_volume",
            &[("push", "0 0 15")],
            &[([-224, 32, 0], [-160, 96, 64])],
        ),
    ];
    map.extend_from_slice(middle);
    map.extend([
        player_spawn(),
        light("-128 0 64", "static_light_map"),
        light("128 0 64", "sdf"),
        entity("func_group", &[], &[([160, 64, 0], [208, 112, 48])]),
        entity(
            "trigger_volume",
            &[("on_fire", "ring")],
            &[([-240, -32, 0], [-208, 32, 64])],
        ),
        entity(
            "kinematic_mover",
            &[("name", "lift"), ("path", "low"), ("speed", "2")],
            &[([96, -32, 0], [144, 32, 16])],
        ),
        waypoint("low", "high", "120 0 8"),
        waypoint("high", "", "120 0 56"),
        entity(
            "entity_spawner",
            &[
                ("origin", "200 0 16"),
                ("archetype", "reference_enemy"),
                ("count", "2"),
            ],
            &[],
        ),
    ]);
    map.extend_from_slice(last);
    map.concat()
}

/// Through the doorway and into both rooms, so it crosses a portal.
const DOORWAY: Box3 = ([-64, -48, 0], [64, 48, 80]);
const WEST_CORNER: [Box3; 2] = [
    ([-240, -112, 0], [-208, -80, 96]),
    ([-208, -112, 0], [-176, -80, 48]),
];
const EAST_CORNER: Box3 = ([192, -112, 0], [240, -64, 32]);

fn volume(keys: &[(&str, &str)], brushes: &[Box3]) -> String {
    entity("blocking_volume", keys, brushes)
}

/// One volume of each kind, and the blank key.
fn every_kind() -> Vec<String> {
    vec![
        volume(&[], &[DOORWAY]),
        volume(&[("blocks", "players")], &WEST_CORNER),
        volume(&[("blocks", "npcs")], &[EAST_CORNER]),
        volume(&[("blocks", "")], &[DOORWAY]),
    ]
}

fn write_map(dir: &BuildDir, name: &str, map: &str) -> PathBuf {
    let maps = dir.path().join("maps");
    std::fs::create_dir_all(&maps).expect("create maps directory");
    let path = maps.join(format!("{name}.map"));
    std::fs::write(&path, map).expect("write fixture map");
    path
}

fn build(dir: &BuildDir, name: &str, map: &str) -> (Output, PathBuf) {
    build_with(dir, name, map, &["--no-cache"])
}

fn build_with(dir: &BuildDir, name: &str, map: &str, flags: &[&str]) -> (Output, PathBuf) {
    let prl = dir.path().join(format!("{name}.prl"));
    let output = prl_build()
        .env("RUST_LOG", "warn")
        .arg(write_map(dir, name, map))
        .arg("-o")
        .arg(&prl)
        .args(flags)
        .args([
            "--no-tui",
            "--sh-probe-spacing",
            "4",
            "--lightmap-density",
            "0.25",
        ])
        .output()
        .expect("spawn prl-build");
    (output, prl)
}

fn logs(output: &Output) -> String {
    format!(
        "stdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

/// Every section payload of the compiled map, by id.
fn compile(dir: &BuildDir, name: &str, map: &str) -> BTreeMap<u32, Vec<u8>> {
    let (output, prl) = build(dir, name, map);
    assert!(output.status.success(), "{name}\n{}", logs(&output));
    sections(&prl)
}

fn sections(prl: &Path) -> BTreeMap<u32, Vec<u8>> {
    let mut cursor = Cursor::new(std::fs::read(prl).expect("read compiled PRL"));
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

/// The ids of the sections that differ, or that only one map has.
fn changed(before: &BTreeMap<u32, Vec<u8>>, after: &BTreeMap<u32, Vec<u8>>) -> BTreeSet<u32> {
    before
        .keys()
        .chain(after.keys())
        .filter(|id| before.get(id) != after.get(id))
        .copied()
        .collect()
}

/// `brush` holds `authored`, in engine metres: map (x, y, z) is engine
/// (-y, z, -x).
fn assert_box(brush: &EnvironmentBrush, (min, max): Box3) {
    let metres = |units: i32| units as f32 * UNIT;
    let expected_min = [-max[1], min[2], -max[0]].map(metres);
    let expected_max = [-min[1], max[2], -min[0]].map(metres);
    let close = |a: f32, b: f32| (a - b).abs() < 1e-5;
    assert_eq!(brush.planes.len(), 6, "{brush:?}");
    for axis in 0..3 {
        assert!(
            close(brush.aabb_min[axis], expected_min[axis])
                && close(brush.aabb_max[axis], expected_max[axis]),
            "{brush:?}: expected {expected_min:?} to {expected_max:?}"
        );
        for (sign, distance) in [(1.0, expected_max[axis]), (-1.0, -expected_min[axis])] {
            assert!(
                brush
                    .planes
                    .iter()
                    .any(|plane| close(plane.normal[axis], sign) && close(plane.distance, distance)),
                "{brush:?}: no plane facing {sign} on axis {axis} at {distance}"
            );
        }
    }
}

#[test]
fn volumes_compile_to_their_section_in_map_order_in_engine_metres() {
    let dir = BuildDir::temp();
    let map = [worldspawn(), player_spawn()].concat() + &every_kind().concat();
    let compiled = compile(&dir, "kinds", &map);
    let section = BlockingVolumesSection::from_bytes(&compiled[&BLOCKING_VOLUMES])
        .expect("BlockingVolumes decodes");

    let blocks: Vec<BlockedBodies> = section.volumes.iter().map(|volume| volume.blocks).collect();
    assert_eq!(
        blocks,
        [
            BlockedBodies::EVERYONE,
            BlockedBodies::PLAYERS,
            BlockedBodies::NPCS,
            BlockedBodies::EVERYONE,
        ]
    );
    let boxes: [&[Box3]; 4] = [&[DOORWAY], &WEST_CORNER, &[EAST_CORNER], &[DOORWAY]];
    for (volume, authored) in section.volumes.iter().zip(boxes) {
        assert_eq!(volume.brushes.len(), authored.len());
        for (brush, &authored) in volume.brushes.iter().zip(authored) {
            assert_box(brush, authored);
        }
    }
}

#[test]
fn volumes_change_no_section_but_their_own_and_the_navmesh() {
    let dir = BuildDir::temp();
    let base = compile(&dir, "base", &furnished_map(&[], &[]));
    for id in [
        SectionId::Cells,
        SectionId::Portals,
        SectionId::Geometry,
        SectionId::NavMesh,
        SectionId::OctahedralShVolume,
        SectionId::Lightmap,
        SectionId::SdfAtlas,
        SectionId::KinematicGeometry,
        SectionId::TriggerVolumes,
        SectionId::EnvironmentVolumes,
        SectionId::MapEntity,
    ] {
        assert!(base.contains_key(&(id as u32)), "the map bakes {id:?}");
    }
    assert!(
        !base.contains_key(&BLOCKING_VOLUMES),
        "a map without a volume has no section for them"
    );

    let players_only = [
        volume(&[("blocks", "players")], &[DOORWAY]),
        volume(&[("blocks", "players")], &WEST_CORNER),
    ];
    let players = compile(&dir, "players", &furnished_map(&[], &players_only));
    assert_eq!(
        changed(&base, &players),
        BTreeSet::from([BLOCKING_VOLUMES]),
        "volumes that stop only players"
    );

    let appended = compile(&dir, "appended", &furnished_map(&[], &every_kind()));
    let mut ids = changed(&base, &appended);
    ids.remove(&NPC_VOLUMES_MAY_CHANGE);
    assert_eq!(
        ids,
        BTreeSet::from([BLOCKING_VOLUMES]),
        "volumes of every kind"
    );

    let interleaved = compile(&dir, "interleaved", &furnished_map(&every_kind(), &[]));
    assert_eq!(
        changed(&appended, &interleaved),
        BTreeSet::new(),
        "the same volumes ahead of the lights, the mover and the brush detail"
    );
}

#[test]
fn cold_builds_agree_and_a_warm_build_after_each_edit_equals_a_cold_one() {
    let dir = BuildDir::temp();
    let npcs = |at: Box3| volume(&[("blocks", "npcs")], &[at]);
    let players = volume(&[("blocks", "players")], &[EAST_CORNER]);
    let edits = [
        ("none", vec![]),
        ("added", vec![npcs(EAST_CORNER)]),
        ("moved", vec![npcs(WEST_CORNER[0])]),
        ("stops everyone", vec![volume(&[], &[WEST_CORNER[0]])]),
        ("stops players", vec![players.clone()]),
        ("stops npcs", vec![npcs(EAST_CORNER)]),
        ("one of each", vec![npcs(DOORWAY), players]),
    ];
    let mut navmeshes = BTreeSet::new();
    for (edit, volumes) in edits {
        let map = furnished_map(&[], &volumes);
        let cold = compile(&dir, "map", &map);
        assert_eq!(cold, compile(&dir, "map", &map), "{edit}: two cold builds");
        // The cache lives beside the map, so each warm build meets the last's.
        for pass in ["after the edit", "again"] {
            let (output, prl) = build_with(&dir, "map", &map, &[]);
            assert!(output.status.success(), "{edit}\n{}", logs(&output));
            assert_eq!(
                changed(&cold, &sections(&prl)),
                BTreeSet::new(),
                "{edit}, warm {pass}"
            );
        }
        navmeshes.insert(cold[&NPC_VOLUMES_MAY_CHANGE].clone());
    }
    // None and players only; east; west, by either key; the doorway.
    assert_eq!(navmeshes.len(), 4, "each edit moves the routes it should");
}

#[test]
fn a_bad_blocks_value_and_a_volume_without_brushes_fail_the_build_by_name() {
    let dir = BuildDir::temp();
    let cases = [
        (
            "placed",
            volume(&[("origin", "8 16 24"), ("blocks", "player")], &[DOORWAY]),
            "entity 2 'blocking_volume' at origin \"8 16 24\" `blocks` must be",
        ),
        (
            "centred",
            volume(&[("blocks", "all")], &[EAST_CORNER]),
            "entity 2 'blocking_volume' centred at \"216 -88 16\" `blocks` must be",
        ),
        (
            "brushless",
            volume(&[("origin", "8 16 24")], &[]),
            "entity 2 'blocking_volume' at origin \"8 16 24\" has no brushes",
        ),
        (
            "nowhere",
            volume(&[], &[]),
            "entity 2 'blocking_volume' has no brushes",
        ),
    ];
    for (name, bad, message) in cases {
        let map = [worldspawn(), player_spawn(), bad].concat();
        let (output, prl) = build(&dir, name, &map);
        assert!(!output.status.success(), "{name} built\n{}", logs(&output));
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(message),
            "{name}: stderr must say `{message}`\n{}",
            logs(&output)
        );
        assert!(!prl.exists(), "{name}: a failed build writes no PRL");
    }
}

/// The lines of a build's stderr about blocking volumes.
fn volume_warnings(dir: &BuildDir, name: &str, map: &str) -> Vec<String> {
    let (output, _) = build(dir, name, map);
    assert!(output.status.success(), "{name}\n{}", logs(&output));
    String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter(|line| line.contains("blocking_volume"))
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_build_warns_once_of_each_volume_a_player_starts_in_or_a_mover_crosses() {
    let dir = BuildDir::temp();
    let placed_well = volume_warnings(&dir, "clean", &furnished_map(&[], &every_kind()));
    assert_eq!(placed_well, Vec::<String>::new());

    let misplaced = [
        volume(
            &[("blocks", "players")],
            &[([-144, -16, 0], [-112, 16, 64])],
        ),
        volume(&[], &[([-240, -112, 0], [-208, -80, 96])]),
        volume(&[("blocks", "npcs")], &[([112, -8, 48], [128, 8, 80])]),
        entity(
            "trigger_teleport",
            &[("target", "pad")],
            &[([160, -112, 0], [176, -96, 32])],
        ),
        entity(
            "teleport_destination",
            &[("name", "pad"), ("origin", "-224 -96 40")],
            &[],
        ),
    ];
    let warnings = volume_warnings(&dir, "misplaced", &furnished_map(&[], &misplaced));
    let expected = [
        "'player_spawn' at origin \"-128 0 32\" stands inside \
         blocking_volume centred at \"-128 0 32\" (stops players)",
        "teleport_destination `pad` at origin \"-224 -96 40\" is inside \
         blocking_volume centred at \"-224 -96 48\" (stops players and NPCs)",
        "kinematic_mover `lift` centred at \"120 0 8\" crosses \
         blocking_volume centred at \"120 0 64\" (stops NPCs)",
    ];
    assert_eq!(warnings.len(), expected.len(), "{warnings:#?}");
    for message in expected {
        assert_eq!(
            warnings
                .iter()
                .filter(|line| line.contains(message))
                .count(),
            1,
            "`{message}` in {warnings:#?}"
        );
    }
}

/// How the leak test finds the player spawn of a room whose east wall has a
/// gap that `plug` fills exactly.
fn spawn_outcome(dir: &BuildDir, name: &str, plug: impl Fn(Box3) -> (Vec<Box3>, String)) -> String {
    let (world_brushes, extra) = plug(([256, 96, 0], [272, 160, 128]));
    let mut brushes = vec![
        ([-16, -16, -16], [272, 272, 0]),
        ([-16, -16, 128], [272, 272, 144]),
        ([-16, -16, 0], [0, 272, 128]),
        ([0, -16, 0], [256, 0, 128]),
        ([0, 256, 0], [256, 272, 128]),
        ([256, -16, 0], [272, 96, 128]),
        ([256, 160, 0], [272, 272, 128]),
    ];
    brushes.extend(world_brushes);
    let map = [
        entity("worldspawn", &[], &brushes),
        entity("player_spawn", &[("origin", "128 128 32")], &[]),
        extra,
    ]
    .concat();
    let output = prl_build()
        .arg(write_map(dir, name, &map))
        .arg("--leaks")
        .output()
        .expect("spawn prl-build");
    assert!(output.status.success(), "{name}\n{}", logs(&output));
    let report: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("stdout is one JSON object");
    let seeds = report["seeds"].as_array().expect("seeds");
    assert_eq!(seeds.len(), 1, "{name}: the spawn alone seeds: {report}");
    seeds[0]["outcome"].as_str().expect("an outcome").to_owned()
}

#[test]
fn a_room_sealed_only_by_a_volume_leaks() {
    let dir = BuildDir::temp();
    let drawn = spawn_outcome(&dir, "drawn", |gap| (vec![gap], String::new()));
    assert_eq!(drawn, "sealed", "a drawn wall in the gap seals the room");
    let volume = spawn_outcome(&dir, "volume", |gap| (Vec::new(), volume(&[], &[gap])));
    assert_eq!(volume, "leaks");
}
