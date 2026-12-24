// Copies of a map group, from map text through `prl-build` to a running level.
// See: context/lib/build_pipeline.md §Map groups

use std::fmt::Write as _;

use postretro_entities::components::kinematic_mover::KinematicMoverComponent;
use postretro_entities::{ComponentKind, Transform};
use postretro_level_loader::LevelWorld;

use super::level_host::{Level, SETTLE};
use super::teleporters_surface_tests::run_prl_build_on;

/// How far apart along the room copies stand, in map units.
const COPY_PITCH: i32 = 128;
const METRES_PER_MAP_UNIT: f32 = 0.0254;
/// How far north of its door each copy's button stands, in map units.
const BUTTON_Y: i32 = 96;

/// A closed room holding whatever the test puts on its floor (z 0). Copy `n`
/// has the ground around `x = n * COPY_PITCH` to itself.
struct RoomMap {
    text: String,
}

impl RoomMap {
    fn for_copies(copies: i32) -> Self {
        let mut map = Self {
            text: String::from("// Format: Standard\n"),
        };
        let (min, max) = ([-64, -192, 0], [copies * COPY_PITCH, 192, 192]);
        let slab = |axis: usize, at_max: bool| {
            let (mut low, mut high) = (min.map(|v| v - 16), max.map(|v| v + 16));
            if at_max {
                low[axis] = max[axis];
            } else {
                high[axis] = min[axis];
            }
            box_brush(low, high)
        };
        let shell: String = (0..3)
            .flat_map(|axis| [slab(axis, false), slab(axis, true)])
            .collect();
        map.entity(&[("classname", "worldspawn")], &shell);
        map.entity(
            &[("classname", "player_spawn"), ("origin", "-32 -160 32")],
            "",
        );
        map.entity(
            &[
                ("classname", "light"),
                ("origin", "0 0 160"),
                ("light", "300"),
                ("_color", "255 255 255"),
                ("_falloff_range", "900"),
            ],
            "",
        );
        map
    }

    fn entity(&mut self, keys: &[(&str, &str)], brushes: &str) {
        self.text.push_str("{\n");
        for (key, value) in keys {
            writeln!(self.text, "\"{key}\" \"{value}\"").unwrap();
        }
        writeln!(self.text, "{brushes}}}").unwrap();
    }

    fn group(&mut self, id: &str, name: &str, link: &str) {
        self.entity(
            &[
                ("classname", "func_group"),
                ("_tb_type", "_tb_group"),
                ("_tb_id", id),
                ("_tb_name", name),
                ("_tb_linked_group_id", link),
            ],
            "",
        );
    }

    /// A door in group `id`, tagged `tag`, that rises `rise` map units.
    fn door(&mut self, copy: i32, id: &str, tag: &str, starts: bool, rise: i32) {
        let x = copy * COPY_PITCH;
        self.entity(
            &[
                ("classname", "kinematic_mover"),
                ("name", "door"),
                ("path", "closed"),
                ("speed", "4"),
                ("move_mode", "once"),
                ("start_on_spawn", if starts { "1" } else { "0" }),
                ("_tags", tag),
                ("_tb_group", id),
            ],
            &box_brush([x - 16, -32, 0], [x + 16, 32, 48]),
        );
        for (name, next, z) in [("closed", "open", 24), ("open", "", 24 + rise)] {
            self.entity(
                &[
                    ("classname", "kinematic_waypoint"),
                    ("name", name),
                    ("next", next),
                    ("origin", &format!("{x} 0 {z}")),
                    ("_tb_group", id),
                ],
                "",
            );
        }
    }

    fn compile_bytes(&self) -> Vec<u8> {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("map-groups.map");
        std::fs::write(&source, &self.text).unwrap();
        run_prl_build_on(&source, &[])
    }

    fn compile(&self) -> LevelWorld {
        load(&self.compile_bytes())
    }
}

fn load(prl_bytes: &[u8]) -> LevelWorld {
    let dir = tempfile::tempdir().unwrap();
    let prl = dir.path().join("map-groups.prl");
    std::fs::write(&prl, prl_bytes).unwrap();
    postretro_level_loader::load_prl(prl.to_str().unwrap()).expect("compiled PRL loads")
}

fn box_brush([x0, y0, z0]: [i32; 3], [x1, y1, z1]: [i32; 3]) -> String {
    let mut brush = String::from("{\n");
    for plane in [
        format!("( {x0} 0 0 ) ( {x0} 1 0 ) ( {x0} 0 1 )"),
        format!("( {x1} 0 0 ) ( {x1} 0 1 ) ( {x1} 1 0 )"),
        format!("( 0 {y0} 0 ) ( 0 {y0} 1 ) ( 1 {y0} 0 )"),
        format!("( 0 {y1} 0 ) ( 1 {y1} 0 ) ( 0 {y1} 1 )"),
        format!("( 0 0 {z0} ) ( 1 0 {z0} ) ( 0 1 {z0} )"),
        format!("( 0 0 {z1} ) ( 0 1 {z1} ) ( 1 0 {z1} )"),
    ] {
        writeln!(brush, "{plane} DebugTextures/debug_ceiling_grey 0 0 0 1 1").unwrap();
    }
    brush.push_str("}\n");
    brush
}

/// Each door's position, by how far along the room it stands.
fn doors(level: &Level) -> Vec<Transform> {
    let registry = level.ctx.registry.borrow();
    let mut doors: Vec<Transform> = registry
        .iter_with_kind(ComponentKind::KinematicMover)
        .map(|(id, _)| *registry.get_component::<Transform>(id).unwrap())
        .collect();
    // Map +x is engine -z.
    doors.sort_by(|a, b| b.position.z.total_cmp(&a.position.z));
    doors
}

/// How far each door has risen since `closed`, in map units.
fn rises(level: &Level, closed: &[Transform]) -> Vec<f32> {
    doors(level)
        .iter()
        .zip(closed)
        .map(|(now, closed)| (now.position - closed.position).y / METRES_PER_MAP_UNIT)
        .collect()
}

// Two copies of a mover share every name; the second's `open` stands higher.
#[test]
fn each_copy_of_a_mover_travels_its_own_nodes_when_played() {
    let mut map = RoomMap::for_copies(2);
    for (copy, id, rise) in [(0, "1", 64), (1, "2", 128)] {
        map.group(id, "door", "");
        map.door(copy, id, "door", true, rise);
    }

    let mut level = Level::install(map.compile());
    let closed = doors(&level);
    assert_eq!(closed.len(), 2);
    level.run(120);
    let travelled = rises(&level, &closed);
    assert!(
        (travelled[0] - 64.0).abs() < 0.1 && (travelled[1] - 128.0).abs() < 0.1,
        "each door rises to its own `open`, in map units: {travelled:?}"
    );
    let registry = level.ctx.registry.borrow();
    for (id, _) in registry.iter_with_kind(ComponentKind::KinematicMover) {
        let mover = registry
            .get_component::<KinematicMoverComponent>(id)
            .unwrap();
        assert_eq!(mover.waypoint_names, ["closed", "open"]);
    }
}

/// One way to author a button for a door of its own group, and which of two
/// copies' doors pressing the second copy's button opens.
struct Button {
    name: &'static str,
    classname: &'static str,
    keys: &'static [(&'static str, &'static str)],
    opens: [bool; 2],
}

const BUTTONS: [Button; 6] = [
    Button {
        name: "scoped_switch",
        classname: "switch",
        keys: &[("target_scope", "group")],
        opens: [false, true],
    },
    Button {
        name: "scoped_touch",
        classname: "trigger_volume",
        keys: &[("activation", "touch"), ("target_scope", "group")],
        opens: [false, true],
    },
    Button {
        name: "scoped_use",
        classname: "trigger_volume",
        keys: &[("activation", "use"), ("target_scope", "group")],
        opens: [false, true],
    },
    Button {
        name: "scoped_path_node",
        classname: "switch",
        keys: &[
            ("command", "go_to_path_node"),
            ("command_arg", "open"),
            ("target_scope", "group"),
        ],
        opens: [false, true],
    },
    Button {
        name: "no_key",
        classname: "switch",
        keys: &[],
        opens: [true, true],
    },
    Button {
        name: "blank_key",
        classname: "switch",
        keys: &[("target_scope", "")],
        opens: [true, true],
    },
];

/// Stand the pawn at copy `copy`'s button, let it settle, and press Use.
fn press(level: &mut Level, copy: i32) {
    let x = (copy * COPY_PITCH) as f32;
    // Beside a switch's south face, or inside a trigger volume.
    let y = (BUTTON_Y - 20) as f32;
    let grounded = level.position().y;
    level.place(glam::Vec3::new(-y, 0.0, -x) * METRES_PER_MAP_UNIT, grounded);
    level.run(SETTLE);
    level.use_pressed = true;
    level.run(60);
}

// Each kind of button stands in two copies of its group, linked or plain; the
// second copy's is pressed.
#[test]
fn a_scoped_button_opens_its_own_copys_door_and_an_unscoped_one_opens_all() {
    let mut map = RoomMap::for_copies(2 * BUTTONS.len() as i32);
    for (index, button) in BUTTONS.iter().enumerate() {
        let link = if index % 2 == 0 { "{abc}" } else { "" };
        for copy in [2 * index as i32, 2 * index as i32 + 1] {
            let id = (copy + 1).to_string();
            map.group(&id, button.name, link);
            map.door(copy, &id, button.name, false, 64);
            let mut keys = vec![
                ("classname", button.classname),
                ("name", button.name),
                ("target_tag", button.name),
                ("_tb_group", id.as_str()),
            ];
            keys.extend(button.keys);
            let x = copy * COPY_PITCH;
            let south = if button.classname == "switch" { 0 } else { 32 };
            map.entity(
                &keys,
                &box_brush([x - 16, BUTTON_Y - south, 0], [x + 16, BUTTON_Y + 8, 64]),
            );
        }
    }

    let mut level = Level::install(map.compile());
    let closed = doors(&level);
    assert_eq!(closed.len(), 2 * BUTTONS.len());
    level.run(SETTLE);
    let mut expected = vec![false; closed.len()];
    for (index, button) in BUTTONS.iter().enumerate() {
        press(&mut level, 2 * index as i32 + 1);
        expected[2 * index..2 * index + 2].copy_from_slice(&button.opens);
        let opened: Vec<bool> = rises(&level, &closed)
            .iter()
            .map(|rise| *rise > 32.0)
            .collect();
        assert_eq!(opened, expected, "after `{}`", button.name);
    }
}

// The level knows a group by its author's name alone.
#[test]
fn a_compiled_level_holds_no_editor_id_link_id_or_prefab_version() {
    let mut map = RoomMap::for_copies(1);
    map.group("990717", "prefab:strongroom@c0ffee123", "{5ca1ab1e-link}");
    map.door(0, "990717", "vault_door", false, 64);
    map.entity(
        &[
            ("classname", "billboard_emitter"),
            ("origin", "0 64 32"),
            ("_tags", "vault_smoke"),
            ("_tb_group", "990717"),
        ],
        "",
    );
    let bytes = map.compile_bytes();
    let holds = |text: &str| bytes.windows(text.len()).any(|at| at == text.as_bytes());
    assert!(holds("strongroom"), "the group's own name is there to find");
    for editor_only in ["990717", "5ca1ab1e", "c0ffee123", "_tb_"] {
        assert!(!holds(editor_only), "`{editor_only}` reached the level");
    }

    let level = Level::install(load(&bytes));
    let registry = level.ctx.registry.borrow();
    for (kind, tag) in [
        (ComponentKind::KinematicMover, "vault_door"),
        (ComponentKind::BillboardEmitter, "vault_smoke"),
    ] {
        let tagged: Vec<_> = registry
            .query_by_component_and_tag(kind, Some(tag))
            .collect();
        assert_eq!(tagged.len(), 1, "{kind:?}");
        let id = tagged[0].0;
        assert_eq!(registry.get_tags(id).unwrap(), [tag]);
        assert_eq!(registry.map_groups().group_of(id), Some(0));
    }
}
