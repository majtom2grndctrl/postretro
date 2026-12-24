// Copies of a map group, from map text through `prl-build` to a running level.
// See: context/lib/build_pipeline.md §Map groups

use postretro_entities::components::kinematic_mover::KinematicMoverComponent;
use postretro_entities::{ComponentKind, Transform};

use super::level_host::{Level, SETTLE};
use super::map_groups_test_map::{
    BUTTON_Y, COPY_PITCH, METRES_PER_MAP_UNIT, RoomMap, box_brush, doors, load,
};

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
