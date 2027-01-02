// What a level script finds through `getMapGroups`, at build and once the level is loaded.
// See: context/lib/scripting.md §12 (Entity addressing)

use serde_json::{Value, json};

use super::level_host::Level;
use super::map_groups_test_map::{COPY_PITCH, RoomMap, box_brush};

/// What a `reporting` script found, by the running level's account.
fn report(level: &Level) -> Value {
    let wire: Value = serde_json::from_str(level.wire.as_ref().expect("the script ran")).unwrap();
    serde_json::from_str(wire["reactions"][0]["name"].as_str().unwrap()).unwrap()
}

/// A level script that carries what `found` evaluates to as a reaction's name.
fn reporting(found: &str) -> String {
    format!(
        r#"
import {{ defineReaction, getMapEntities, getMapGroups }} from "postretro";
import {{ playSound }} from "postretro/ui";
{found}
export const setupLevel = () => ({{
  reactions: [defineReaction(JSON.stringify(found()), playSound("ding"))],
}});
"#
    )
}

/// Every kind `getMapEntities` answers, and whether the build answers it too.
const KINDS: [(&str, bool); 13] = [
    ("mover", true),
    ("trigger", true),
    ("teleporter", true),
    ("ghostLink", true),
    ("light", true),
    ("fog", false),
    ("emissive", false),
    ("emitter", false),
    ("spawner", true),
    ("itemSpawn", true),
    ("trap", true),
    ("attackPool", true),
    ("seam", true),
];

/// One entity of every kind on copy `copy`'s ground, tagged `tag`, in group `id`.
fn one_of_each(map: &mut RoomMap, copy: i32, id: &str, tag: &str) {
    let x = copy * COPY_PITCH;
    map.door(copy, id, tag, false, 64);
    let volume = box_brush([x - 16, 64, 0], [x + 16, 128, 64]);
    let volumes: [(&str, &[(&str, &str)]); 6] = [
        ("trigger_volume", &[("activation", "use")]),
        ("trigger_teleport", &[("target", "there")]),
        ("ghost_link", &[("landmark", "here"), ("target", "there")]),
        ("fog_volume", &[]),
        ("emissive_volume", &[]),
        (
            "level_seam",
            &[
                ("target", "next_map"),
                ("landmark", "here"),
                ("activation", "use"),
            ],
        ),
    ];
    let shared = [("name", tag), ("_tags", tag), ("_tb_group", id)];
    for (classname, own) in volumes {
        map.entity(
            &[&[("classname", classname)][..], own, &shared].concat(),
            &volume,
        );
    }
    let origin = format!("{x} 96 96");
    let points: [(&str, &[(&str, &str)]); 6] = [
        (
            "light",
            &[
                ("light", "200"),
                ("_color", "255 255 255"),
                ("_falloff_range", "128"),
            ],
        ),
        ("billboard_emitter", &[]),
        ("entity_spawner", &[("archetype", "reference_enemy")]),
        ("item_spawn", &[("item", "reference_shotgun")]),
        ("projectile_trap", &[("weapon", "enemy_rifle")]),
        ("ai_attack_pool", &[("member_tag", tag)]),
    ];
    let shared = [("origin", &*origin), ("_tags", tag), ("_tb_group", id)];
    for (classname, own) in points {
        map.entity(
            &[&[("classname", classname)][..], own, &shared].concat(),
            "",
        );
    }
}

// The script throws on any difference, so a build that finds something else
// fails, and so does a level that does.
#[test]
fn a_group_answers_for_every_kind_inside_it_at_any_depth_and_for_nothing_else() {
    let mut map = RoomMap::for_copies(4);
    for (name, x) in [("here", 0), ("there", 128)] {
        map.entity(
            &[
                ("classname", "teleport_destination"),
                ("name", name),
                ("origin", &format!("{x} -160 32")),
            ],
            "",
        );
    }
    map.group("1", "room", "");
    map.group_in("1", "2", "hall", "");
    map.group_in("2", "3", "vault", "");
    map.group("4", "yard", "");
    for (copy, id, tag) in [
        (0, "3", "in_vault"),
        (1, "1", "in_room"),
        (2, "4", "in_yard"),
        (3, "", "loose"),
    ] {
        one_of_each(&mut map, copy, id, tag);
    }

    let everything = json!(["in_vault@0", "in_room@128"]);
    let expected = json!({
        "room": everything,
        "room, no tag given": everything,
        "room, by tag": ["in_vault@0"],
        "room, a tag outside it": [],
        "hall": ["in_vault@0"],
        "vault": ["in_vault@0"],
        "yard": ["in_yard@256"],
    });
    let kinds: serde_json::Map<String, Value> = KINDS
        .iter()
        .map(|&(kind, at_build)| (kind.to_owned(), at_build.into()))
        .collect();
    let kinds = Value::Object(kinds);
    map.script(
        "kinds.ts",
        &reporting(&format!(
            r#"
const EXPECTED = JSON.stringify({expected});
const KINDS: Record<string, boolean> = {kinds};
const where = (found: any[]) => found.map((e) => `${{e.tags}}@${{Math.round(-e.position.z / 0.0254)}}`);
const found = () => Object.entries(KINDS).map(([kind, atBuild]: any) => {{
  const inside = (name: string, filter?: any) => {{
    const groups = getMapGroups(name);
    if (groups.length !== 1) throw new Error(`${{groups.length}} groups named ${{name}}`);
    return where(groups[0].getMapEntities(kind, filter));
  }};
  // The build answers nothing for a kind it does not know, grouped or not.
  if (!atBuild && getMapEntities(kind).length === 0) return "none";
  const got = JSON.stringify({{
    "room": inside("room"),
    "room, no tag given": inside("room", {{}}),
    "room, by tag": inside("room", {{ tag: "in_vault" }}),
    "room, a tag outside it": inside("room", {{ tag: "loose" }}),
    "hall": inside("hall"),
    "vault": inside("vault"),
    "yard": inside("yard"),
  }});
  // Compared as sorted text, since Rust wrote the expected keys in its order.
  const sorted = (text: string) => JSON.stringify(Object.entries(JSON.parse(text)).sort());
  if (sorted(got) !== sorted(EXPECTED)) throw new Error(`${{kind}}: ${{got}}`);
  return "matches";
}});
"#
        )),
    );

    let level = Level::install(map.compile());
    assert_eq!(report(&level), json!(vec!["matches"; KINDS.len()]));
}

// The level drops a bake-only light, and with it the group that holds nothing
// else.
#[test]
fn the_build_and_the_level_list_the_same_groups_of_one_name() {
    let mut map = RoomMap::for_copies(3);
    for id in ["1", "2", "3"] {
        map.group(id, "vent", "");
    }
    map.entity(
        &[("classname", "fog_volume"), ("_tb_group", "1")],
        &box_brush([-16, 64, 0], [16, 128, 64]),
    );
    map.entity(
        &[
            ("classname", "light"),
            ("origin", "128 96 96"),
            ("light", "200"),
            ("_color", "255 255 255"),
            ("_falloff_range", "128"),
            ("_bake_only", "1"),
            ("_tb_group", "2"),
        ],
        "",
    );
    map.launcher(2, "3");
    map.script(
        "vents.ts",
        &reporting(
            r#"
const found = () => {
  const traps = getMapGroups("vent").map((vent) => vent.getMapEntities("trap").length);
  if (traps.join() !== "0,1") throw new Error(`traps in each vent: ${traps}`);
  return traps;
};
"#,
        ),
    );
    let level = Level::install(map.compile());
    assert_eq!(report(&level), json!([0, 1]));
}

#[test]
fn a_prefab_is_found_by_its_own_name_and_a_group_without_a_name_by_none() {
    let names = [
        "prefab:dart_trap@a1b2c3d4e",
        "prefab:dart_trap@f5e6d7c8b",
        "prefab:dart_trap",
        "dart_trap",
        "Unnamed",
        "",
    ];
    let mut map = RoomMap::for_copies(names.len() as i32);
    for (copy, name) in names.iter().enumerate() {
        let id = (copy + 1).to_string();
        map.group(&id, name, "");
        map.launcher(copy as i32, &id);
    }
    map.script(
        "names.ts",
        &reporting(
            r#"
const found = () => ["dart_trap", "prefab:dart_trap", "Unnamed", ""]
  .map((name) => getMapGroups(name).length);
"#,
        ),
    );
    let level = Level::install(map.compile());
    assert_eq!(report(&level), json!([4, 0, 0, 0]));
}

/// A map with groups that hold nothing a script can ask for.
fn out_of_reach() -> RoomMap {
    let mut map = RoomMap::for_copies(2);
    map.group("1", "crates", "");
    map.entity(
        &[("classname", "func_group"), ("_tb_group", "1")],
        &box_brush([-16, 64, 0], [16, 96, 32]),
    );
    map.entity(
        &[
            ("classname", "kinematic_waypoint"),
            ("name", "spare"),
            ("origin", "0 0 32"),
            ("_tb_group", "1"),
        ],
        "",
    );
    map.group("2", "barracks", "");
    for (classname, origin) in [
        ("prop_mesh", "128 96 8"),
        ("reference_enemy", "128 0 32"),
        ("player_spawn", "64 -160 32"),
    ] {
        map.entity(
            &[
                ("classname", classname),
                ("origin", origin),
                (
                    "model",
                    "models/decraniated_low_poly_retro_pixel/scene.gltf",
                ),
                ("_tb_group", "2"),
            ],
            "",
        );
    }
    map
}

const NO_SUCH_NAME: &str = "no map group has the name";
const NOTHING_IN_REACH: &str = "holds nothing a level script can reach";

#[test]
fn a_name_that_finds_nothing_warns_at_build_and_returns_nothing_in_the_level() {
    let mut map = out_of_reach();
    map.script(
        "nothing.ts",
        &reporting(
            r#"
const found = () => ["crate", "crates", "barracks"].map((name) => getMapGroups(name).length);
"#,
        ),
    );
    let (built, said) = map.build();
    assert!(built, "{said}");
    for (name, why) in [
        ("crate", NO_SUCH_NAME),
        ("crates", NOTHING_IN_REACH),
        ("barracks", NOTHING_IN_REACH),
    ] {
        let warning = said
            .lines()
            .find(|line| line.contains(&format!("getMapGroups(\"{name}\")")))
            .unwrap_or_else(|| panic!("no warning for `{name}`:\n{said}"));
        assert!(
            warning.contains("WARN") && warning.contains(why),
            "{warning}"
        );
    }
    let level = Level::install(map.compile());
    assert_eq!(report(&level), json!([0, 0, 0]));
}

// The script stops at the missing group, and the reason is still in the output.
#[test]
fn asking_a_group_that_is_not_there_fails_the_build_in_both_languages() {
    for (file, script) in [
        (
            "missing.ts",
            r#"
            import { getMapGroups } from "postretro";
            export const setupLevel = () => {
              getMapGroups("renamed")[0].getMapEntities("light");
              return { reactions: [] };
            };
            "#,
        ),
        (
            "missing.luau",
            r#"
            local Postretro = require("postretro")
            function setupLevel(_ctx)
              Postretro.getMapGroups("renamed")[1]:getMapEntities("light")
              return { reactions = {} }
            end
            "#,
        ),
    ] {
        let mut map = RoomMap::for_copies(1);
        map.script(file, script);
        let (built, said) = map.build();
        assert!(!built, "{file} compiled:\n{said}");
        assert!(
            said.contains("getMapGroups(\"renamed\")") && said.contains(NO_SUCH_NAME),
            "{file}:\n{said}"
        );
    }
}
