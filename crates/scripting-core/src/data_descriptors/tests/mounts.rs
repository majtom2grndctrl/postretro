// Tests: `components.mesh` key set and the `mounts` table, parsed by
// both descriptor readers.
// See: context/lib/entity_model.md §2 (MeshComponent)

use super::super::*;
use super::common::*;
use postretro_entities::data_descriptors::MountDescriptor;

const KNOWN_MESH_KEYS: &str =
    "model, attachments, shadowBiasScale, shadowOnly, animations, defaultState, locomotion, mounts";

fn js_player(mesh_fields: &str) -> String {
    format!(
        r#"({{ canonicalName: "player", components: {{ mesh: {{ model: "models/exo_red/model.gltf", {mesh_fields} }} }} }})"#
    )
}

fn lua_player(mesh_fields: &str) -> String {
    format!(
        r#"return {{ canonicalName = "player", components = {{ mesh = {{ model = "models/exo_red/model.gltf", {mesh_fields} }} }} }}"#
    )
}

fn js_error(source: &str) -> String {
    eval_js(source, |ctx, value| {
        entity_descriptor_from_js(ctx, value)
            .expect_err("QuickJS must reject the descriptor")
            .to_string()
    })
}

fn lua_error(source: &str) -> String {
    eval_lua(source, |value| {
        entity_descriptor_from_lua(value)
            .expect_err("Luau must reject the descriptor")
            .to_string()
    })
}

fn mount(weapon: &str, attachments: &[(&str, &str)]) -> MountDescriptor {
    MountDescriptor {
        item: weapon.to_string(),
        attachments: Some(
            attachments
                .iter()
                .map(|(socket, model)| (socket.to_string(), model.to_string()))
                .collect(),
        ),
        holstered: None,
        muzzle_socket: None,
    }
}

#[test]
fn weapon_mounts_parse_identically_in_both_runtimes() {
    let js = eval_js(
        &js_player(
            r#"mounts: [
                { item: "reference_rifle", attachments: { hand_r: "models/cyberpunk_weapons/rifle/exo_red.gltf" } },
                { item: "reference_pistol", attachments: { hand_r: "models/cyberpunk_weapons/pistol/exo_red.gltf", back: "models/holster/exo_red.gltf" } },
            ]"#,
        ),
        |ctx, value| entity_descriptor_from_js(ctx, value).unwrap(),
    );
    let lua = eval_lua(
        &lua_player(
            r#"mounts = {
                { item = "reference_rifle", attachments = { hand_r = "models/cyberpunk_weapons/rifle/exo_red.gltf" } },
                { item = "reference_pistol", attachments = { hand_r = "models/cyberpunk_weapons/pistol/exo_red.gltf", back = "models/holster/exo_red.gltf" } },
            }"#,
        ),
        |value| entity_descriptor_from_lua(value).unwrap(),
    );
    assert_eq!(js, lua, "both runtimes produce one descriptor");
    let mesh = js.mesh.expect("mesh parses");
    assert_eq!(
        mesh.mounts,
        Some(vec![
            mount(
                "reference_rifle",
                &[("hand_r", "models/cyberpunk_weapons/rifle/exo_red.gltf")]
            ),
            mount(
                "reference_pistol",
                &[
                    ("hand_r", "models/cyberpunk_weapons/pistol/exo_red.gltf"),
                    ("back", "models/holster/exo_red.gltf"),
                ]
            ),
        ])
    );
    assert_eq!(
        mesh.mount("reference_pistol")
            .map(|entry| entry.attachments.as_ref().map(|a| a.len())),
        Some(Some(2))
    );
    assert!(mesh.mount("reference_shotgun").is_none());
    let mut models: Vec<_> = mesh.mount_models().collect();
    models.sort();
    assert_eq!(
        models,
        [
            "models/cyberpunk_weapons/pistol/exo_red.gltf",
            "models/cyberpunk_weapons/rifle/exo_red.gltf",
            "models/holster/exo_red.gltf",
        ]
    );
}

// No table opts out silently; an empty table is still a declared one.
#[test]
fn an_absent_table_is_none_and_an_empty_one_is_declared() {
    let absent = eval_js(&js_player(""), |ctx, value| {
        entity_descriptor_from_js(ctx, value).unwrap()
    });
    let undefined = eval_js(&js_player("mounts: undefined"), |ctx, value| {
        entity_descriptor_from_js(ctx, value).unwrap()
    });
    let lua_absent = eval_lua(&lua_player(""), |value| {
        entity_descriptor_from_lua(value).unwrap()
    });
    for descriptor in [&absent, &undefined, &lua_absent] {
        assert_eq!(descriptor.mesh.as_ref().unwrap().mounts, None);
    }
    let js_empty = eval_js(&js_player("mounts: []"), |ctx, value| {
        entity_descriptor_from_js(ctx, value).unwrap()
    });
    let lua_empty = eval_lua(&lua_player("mounts = {}"), |value| {
        entity_descriptor_from_lua(value).unwrap()
    });
    assert_eq!(js_empty.mesh.unwrap().mounts, Some(Vec::new()));
    assert_eq!(lua_empty.mesh.unwrap().mounts, Some(Vec::new()));
}

// Each load rule rejects in both runtimes with the same text, naming the
// character.
#[test]
fn weapon_mount_load_rules_reject_identically_naming_the_character() {
    let cases = [
        (
            "misspelled mesh key",
            r#"weaponMount: []"#,
            r#"weaponMount = {}"#,
            format!(
                "entity `player`: `components.mesh.weaponMount` is not a mesh field; expected one of {KNOWN_MESH_KEYS}"
            ),
        ),
        (
            "unknown entry key",
            r#"mounts: [{ item: "reference_rifle", attachments: { hand_r: "models/rifle/exo_red.gltf" }, socket: "hand_r" }]"#,
            r#"mounts = {{ item = "reference_rifle", attachments = { hand_r = "models/rifle/exo_red.gltf" }, socket = "hand_r" }}"#,
            "entity `player`: `components.mesh.mounts[0].socket` is not a weapon-mount field; expected `item`, `attachments`, `holstered` or `muzzleSocket`".to_string(),
        ),
        (
            "duplicated weapon",
            r#"mounts: [
                { item: "reference_rifle", attachments: { hand_r: "models/rifle/exo_red.gltf" } },
                { item: "reference_rifle", attachments: { hand_r: "models/rifle/other.gltf" } },
            ]"#,
            r#"mounts = {
                { item = "reference_rifle", attachments = { hand_r = "models/rifle/exo_red.gltf" } },
                { item = "reference_rifle", attachments = { hand_r = "models/rifle/other.gltf" } },
            }"#,
            "entity `player`: `components.mesh.mounts[1].item` repeats item `reference_rifle`; each item takes one entry".to_string(),
        ),
        (
            "empty attachment map",
            r#"mounts: [{ item: "reference_rifle", attachments: {} }]"#,
            r#"mounts = {{ item = "reference_rifle", attachments = {} }}"#,
            "entity `player`: `components.mesh.mounts[0].attachments` for item `reference_rifle` is empty; an entry mounts at least one socket".to_string(),
        ),
        (
            "empty weapon name",
            r#"mounts: [{ item: "", attachments: { hand_r: "models/rifle/exo_red.gltf" } }]"#,
            r#"mounts = {{ item = "", attachments = { hand_r = "models/rifle/exo_red.gltf" } }}"#,
            "entity `player`: `components.mesh.mounts[0].item` must be a non-empty weapon or gear name".to_string(),
        ),
        (
            "empty socket name",
            r#"mounts: [{ item: "reference_rifle", attachments: { "": "models/rifle/exo_red.gltf" } }]"#,
            r#"mounts = {{ item = "reference_rifle", attachments = { [""] = "models/rifle/exo_red.gltf" } }}"#,
            "entity `player`: `components.mesh.mounts[0].attachments` must not contain an empty socket name".to_string(),
        ),
        (
            "weapon still a handle",
            r#"mounts: [{ item: { canonicalName: "reference_rifle" }, attachments: { hand_r: "models/rifle/exo_red.gltf" } }]"#,
            r#"mounts = {{ item = { canonicalName = "reference_rifle" }, attachments = { hand_r = "models/rifle/exo_red.gltf" } }}"#,
            "entity `player`: `components.mesh.mounts[0].item` must be a weapon or gear name; `defineEntity` lowers a weapon's `defineEntity` value or a `defineGear` handle to its name".to_string(),
        ),
        (
            "table not a list",
            r#"mounts: { reference_rifle: { hand_r: "models/rifle/exo_red.gltf" } }"#,
            r#"mounts = { reference_rifle = { hand_r = "models/rifle/exo_red.gltf" } }"#,
            "entity `player`: `components.mesh.mounts` must be an array of item entries with `attachments` and/or `holstered`, or `muzzleSocket`".to_string(),
        ),
        (
            "entry not an object",
            r#"mounts: ["reference_rifle"]"#,
            r#"mounts = { "reference_rifle" }"#,
            "entity `player`: `components.mesh.mounts[0]` must be an item object with `attachments` and/or `holstered`, or `muzzleSocket`".to_string(),
        ),
    ];
    for (label, js_fields, lua_fields, expected) in cases {
        let js = js_error(&js_player(js_fields));
        let lua = lua_error(&lua_player(lua_fields));
        assert!(
            js.contains(&expected),
            "QuickJS {label}: expected {expected:?}, got {js}"
        );
        assert_eq!(js, lua, "{label}: both runtimes reject with one message");
    }
}

// The table was renamed with no alias: the retired mesh key and the retired
// entry key reject in both runtimes, naming the key and the character, and
// the same table under the new names loads.
#[test]
fn retired_mount_table_keys_reject_while_the_renamed_table_loads_in_both_runtimes() {
    let model = "models/rifle/exo_red.gltf";
    let cases = [
        (
            "retired mesh key",
            format!(r#"weaponMounts: [{{ item: "reference_rifle", attachments: {{ hand_r: "{model}" }} }}]"#),
            format!(r#"weaponMounts = {{ {{ item = "reference_rifle", attachments = {{ hand_r = "{model}" }} }} }}"#),
            format!(
                "entity `player`: `components.mesh.weaponMounts` is not a mesh field; expected one of {KNOWN_MESH_KEYS}"
            ),
        ),
        (
            "retired entry key",
            format!(r#"mounts: [{{ weapon: "reference_rifle", attachments: {{ hand_r: "{model}" }} }}]"#),
            format!(r#"mounts = {{ {{ weapon = "reference_rifle", attachments = {{ hand_r = "{model}" }} }} }}"#),
            "entity `player`: `components.mesh.mounts[0].weapon` is not a weapon-mount field; expected `item`, `attachments`, `holstered` or `muzzleSocket`".to_string(),
        ),
    ];
    for (label, js_fields, lua_fields, expected) in cases {
        let js = js_error(&js_player(&js_fields));
        let lua = lua_error(&lua_player(&lua_fields));
        assert!(
            js.contains(&expected),
            "QuickJS {label}: expected {expected:?}, got {js}"
        );
        assert_eq!(js, lua, "{label}: both runtimes reject with one message");
    }

    let js = eval_js(
        &js_player(&format!(
            r#"mounts: [{{ item: "reference_rifle", attachments: {{ hand_r: "{model}" }} }}]"#
        )),
        |ctx, value| entity_descriptor_from_js(ctx, value).unwrap(),
    );
    let lua = eval_lua(
        &lua_player(&format!(
            r#"mounts = {{ {{ item = "reference_rifle", attachments = {{ hand_r = "{model}" }} }} }}"#
        )),
        |value| entity_descriptor_from_lua(value).unwrap(),
    );
    let expected = Some(vec![mount("reference_rifle", &[("hand_r", model)])]);
    assert_eq!(js.mesh.unwrap().mounts, expected);
    assert_eq!(lua.mesh.unwrap().mounts, expected);
}

// A body muzzle excludes prop maps; each shape loads, and a muzzle entry
// carries no attachments.
#[test]
fn body_muzzle_excludes_prop_maps_in_both_runtimes() {
    let model = "models/rifle/exo_red.gltf";
    let cases = [
        (
            "both",
            format!(
                r#"mounts: [{{ item: "arm_cannon", attachments: {{ hand_r: "{model}" }}, muzzleSocket: "cannon_tip" }}]"#
            ),
            format!(
                r#"mounts = {{ {{ item = "arm_cannon", attachments = {{ hand_r = "{model}" }}, muzzleSocket = "cannon_tip" }} }}"#
            ),
            "entity `player`: `components.mesh.mounts[0]` names `muzzleSocket` beside `attachments` or `holstered`; a built-in weapon cannot mount props",
        ),
        (
            "neither",
            r#"mounts: [{ item: "arm_cannon" }]"#.to_string(),
            r#"mounts = { { item = "arm_cannon" } }"#.to_string(),
            "entity `player`: `components.mesh.mounts[0]` must name `attachments`, `holstered` or `muzzleSocket`",
        ),
        (
            "empty muzzle socket",
            r#"mounts: [{ item: "arm_cannon", muzzleSocket: "" }]"#.to_string(),
            r#"mounts = { { item = "arm_cannon", muzzleSocket = "" } }"#.to_string(),
            "entity `player`: `components.mesh.mounts[0].muzzleSocket` must be a non-empty socket name",
        ),
        (
            "non-string muzzle socket",
            r#"mounts: [{ item: "arm_cannon", muzzleSocket: 7 }]"#.to_string(),
            r#"mounts = { { item = "arm_cannon", muzzleSocket = 7 } }"#.to_string(),
            "entity `player`: `components.mesh.mounts[0].muzzleSocket` must be a socket name string",
        ),
        (
            "present and empty attachments",
            r#"mounts: [{ item: "arm_cannon", attachments: {} }]"#.to_string(),
            r#"mounts = { { item = "arm_cannon", attachments = {} } }"#.to_string(),
            "entity `player`: `components.mesh.mounts[0].attachments` for item `arm_cannon` is empty; an entry mounts at least one socket",
        ),
    ];
    for (label, js_fields, lua_fields, expected) in cases {
        let js = js_error(&js_player(&js_fields));
        let lua = lua_error(&lua_player(&lua_fields));
        assert!(
            js.contains(expected),
            "QuickJS {label}: expected {expected:?}, got {js}"
        );
        assert_eq!(js, lua, "{label}: both runtimes reject with one message");
    }

    let js = eval_js(
        &js_player(&format!(
            r#"mounts: [{{ item: "arm_cannon", muzzleSocket: "cannon_tip" }}, {{ item: "rifle", attachments: {{ hand_r: "{model}" }} }}]"#
        )),
        |ctx, value| entity_descriptor_from_js(ctx, value).unwrap(),
    );
    let lua = eval_lua(
        &lua_player(&format!(
            r#"mounts = {{ {{ item = "arm_cannon", muzzleSocket = "cannon_tip" }}, {{ item = "rifle", attachments = {{ hand_r = "{model}" }} }} }}"#
        )),
        |value| entity_descriptor_from_lua(value).unwrap(),
    );
    let expected = Some(vec![
        MountDescriptor {
            item: "arm_cannon".to_string(),
            attachments: None,
            holstered: None,
            muzzle_socket: Some("cannon_tip".to_string()),
        },
        mount("rifle", &[("hand_r", model)]),
    ]);
    assert_eq!(js.mesh.as_ref().unwrap().mounts, expected);
    assert_eq!(lua.mesh.as_ref().unwrap().mounts, expected);
    let mesh = js.mesh.unwrap();
    assert_eq!(mesh.mount_models().collect::<Vec<_>>(), vec![model]);
}

/// An NPC whose attacks fire `rifle` and `pistol`, by value, with `mounts` as its table.
fn js_npc(mounts: &str) -> String {
    format!(
        r#"(() => {{
            const aim = {{ kind: "stance", name: "aim", animation: "aim" }};
            const rifle = {{ canonicalName: "rifle", components: {{ weapon: {{}} }} }};
            const pistol = {{ canonicalName: "pistol", components: {{ weapon: {{}} }} }};
            const shoot = {{ kind: "attack", name: "shoot", weapon: rifle, beginningStance: aim, release: {{ animation: "fire" }} }};
            const alt = {{ kind: "attack", name: "alt", weapon: pistol, beginningStance: aim, release: {{ animation: "fire" }} }};
            return {{ canonicalName: "trooper", components: {{
                mesh: {{ model: "models/trooper/model.gltf", mounts: {mounts} }},
                behavior: {{
                    initial: "approach", moveSpeed: 3,
                    activities: {{ approach: {{ animation: "walk", motion: "chaseTarget" }} }},
                    transitions: {{ approach: [{{ to: aim }}], aim: [{{ to: shoot }}, {{ to: alt, when: {{ op: "ge", a: {{ op: "input", name: "@brain.timeInActivityMs" }}, b: {{ op: "const", value: 2000 }} }} }}] }}
                }}
            }} }};
        }})()"#
    )
}

fn lua_npc(mounts: &str) -> String {
    format!(
        r#"local aim = {{ kind = "stance", name = "aim", animation = "aim" }}
        local rifle = {{ canonicalName = "rifle", components = {{ weapon = {{}} }} }}
        local pistol = {{ canonicalName = "pistol", components = {{ weapon = {{}} }} }}
        local shoot = {{ kind = "attack", name = "shoot", weapon = rifle, beginningStance = aim, release = {{ animation = "fire" }} }}
        local alt = {{ kind = "attack", name = "alt", weapon = pistol, beginningStance = aim, release = {{ animation = "fire" }} }}
        return {{ canonicalName = "trooper", components = {{
            mesh = {{ model = "models/trooper/model.gltf", mounts = {mounts} }},
            behavior = {{
                initial = "approach", moveSpeed = 3,
                activities = {{ approach = {{ animation = "walk", motion = "chaseTarget" }} }},
                transitions = {{ approach = {{ {{ to = aim }} }}, aim = {{ {{ to = shoot }}, {{ to = alt, when = {{ op = "ge", a = {{ op = "input", name = "@brain.timeInActivityMs" }}, b = {{ op = "const", value = 2000 }} }} }} }} }}
            }}
        }} }}"#
    )
}

// Without equipment, two weapons not built into the rig reject whatever their
// sockets or models; a `muzzleSocket` weapon never counts.
#[test]
fn npc_without_equipment_rejects_two_wieldable_weapons_in_both_runtimes() {
    for (rifle_socket, pistol_socket, pistol_model) in [
        ("hand_r", "hand_r", "models/a.gltf"),
        ("hand_r", "hand_r", "models/b.gltf"),
        ("hand_r", "hip", "models/b.gltf"),
    ] {
        let js = js_error(&js_npc(&format!(
            r#"[
            {{ item: "rifle", attachments: {{ {rifle_socket}: "models/a.gltf" }} }},
            {{ item: "pistol", attachments: {{ {pistol_socket}: "{pistol_model}" }} }}]"#
        )));
        let lua = lua_error(&lua_npc(&format!(
            r#"{{
            {{ item = "rifle", attachments = {{ {rifle_socket} = "models/a.gltf" }} }},
            {{ item = "pistol", attachments = {{ {pistol_socket} = "{pistol_model}" }} }} }}"#
        )));
        for name in ["trooper", "pistol", "rifle", "only one may be wieldable"] {
            assert!(js.contains(name), "{js}");
        }
        assert_eq!(js, lua);
    }
    for both_builtin in [false, true] {
        let js_rifle = if both_builtin {
            r#"{ item: "rifle", muzzleSocket: "cannon_tip" }"#
        } else {
            r#"{ item: "rifle", attachments: { hand_r: "models/a.gltf" } }"#
        };
        let lua_rifle = if both_builtin {
            r#"{ item = "rifle", muzzleSocket = "cannon_tip" }"#
        } else {
            r#"{ item = "rifle", attachments = { hand_r = "models/a.gltf" } }"#
        };
        let js = eval_js(
            &js_npc(&format!(
                r#"[{js_rifle}, {{ item: "pistol", muzzleSocket: "other_tip" }}]"#
            )),
            |ctx, value| entity_descriptor_from_js(ctx, value).unwrap(),
        );
        let lua = eval_lua(
            &lua_npc(&format!(
                r#"{{{lua_rifle}, {{ item = "pistol", muzzleSocket = "other_tip" }} }}"#
            )),
            |value| entity_descriptor_from_lua(value).unwrap(),
        );
        assert_eq!(js.mesh, lua.mesh);
    }
}

// A model path that breaks the content-relative rule weapon models follow
// rejects load in both runtimes, as `components.weapon.viewmodel` does.
#[test]
fn weapon_mount_model_paths_follow_the_weapon_model_path_rule() {
    let expected = "entity `player`: `components.mesh.mounts[0].attachments.hand_r` must be a non-empty, content-relative model path using forward slashes with no parent traversal";
    for path in [
        "",
        "../models/rifle/exo_red.gltf",
        "models/../../rifle.gltf",
        "/models/rifle/exo_red.gltf",
        "C:/models/rifle/exo_red.gltf",
        r"models\\rifle\\exo_red.gltf",
    ] {
        let js = js_error(&js_player(&format!(
            r#"mounts: [{{ item: "reference_rifle", attachments: {{ hand_r: "{path}" }} }}]"#
        )));
        let lua = lua_error(&lua_player(&format!(
            r#"mounts = {{ {{ item = "reference_rifle", attachments = {{ hand_r = "{path}" }} }} }}"#
        )));
        assert!(js.contains(expected), "{path:?}: {js}");
        assert_eq!(js, lua, "{path:?}");
    }
}

// Every other mesh key also rejects, and a descriptor without a canonical name
// is named by its absence. The mesh keys content uses today still parse.
#[test]
fn unknown_mesh_keys_reject_in_both_runtimes_and_known_ones_parse() {
    let js = js_error(r#"({ components: { mesh: { model: "m", thirdPersonModel: "x" } } })"#);
    let lua =
        lua_error(r#"return { components = { mesh = { model = "m", thirdPersonModel = "x" } } }"#);
    assert!(
        js.contains(&format!(
            "an entity without a canonicalName: `components.mesh.thirdPersonModel` is not a mesh field; expected one of {KNOWN_MESH_KEYS}"
        )),
        "{js}"
    );
    assert_eq!(js, lua);

    let js_known = eval_js(
        &js_player(
            r#"attachments: { hand_l: "models/shield.gltf" }, shadowBiasScale: 2, shadowOnly: true,
               animations: { idle: { clip: "idle", loop: true } }, defaultState: "idle",
               locomotion: { speedScale: false }, mounts: []"#,
        ),
        |ctx, value| entity_descriptor_from_js(ctx, value).unwrap(),
    );
    let lua_known = eval_lua(
        &lua_player(
            r#"attachments = { hand_l = "models/shield.gltf" }, shadowBiasScale = 2, shadowOnly = true,
               animations = { idle = { clip = "idle", loop = true } }, defaultState = "idle",
               locomotion = { speedScale = false }, mounts = {}"#,
        ),
        |value| entity_descriptor_from_lua(value).unwrap(),
    );
    assert_eq!(js_known, lua_known);
}

// `thirdPersonModel` is retired: the character's `mounts` table is the
// only third-person source, so a weapon carrying the old field is rejected as
// an unknown field rather than silently ignored.
#[test]
fn retired_third_person_model_rejects_as_an_unknown_weapon_field_in_both_runtimes() {
    let js = js_error(
        r#"({ components: { weapon: {
            damage: 12, range: 64, primary: { trigger: "press", recoveryMs: 180, steps: [{ kind: "shot" }] }, resolution: "hitscan",
            thirdPersonModel: "models/smg/model.gltf"
        } } })"#,
    );
    let lua = lua_error(
        r#"return { components = { weapon = {
            damage = 12, range = 64, primary = { trigger = "press", recoveryMs = 180, steps = { { kind = "shot" } } }, resolution = "hitscan",
            thirdPersonModel = "models/smg/model.gltf"
        } } }"#,
    );
    for error in [&js, &lua] {
        assert!(
            error.contains("unknown field `thirdPersonModel`"),
            "{error}"
        );
    }
}

const MOUNTS_SURFACE_TS_SRC: &str =
    include_str!("../../../../../content/dev/scripts/mounts-surface.ts");
const MOUNTS_SURFACE_LUAU_SRC: &str =
    include_str!("../../../../../content/dev/scripts/mounts-surface.luau");

// U1/S3: the `mesh.mounts` Scripting surface example, shipped as `content/dev`
// content, lowers to identical descriptors from TypeScript and Luau: a
// limitator-shaped entity mounting its one modal rifle on one bake, its attacks
// firing the rifle's two modes, and a body-built weapon naming a muzzle socket,
// its attack firing the cannon's single-shot mode, with the held-shot guard in
// its rows.
#[test]
fn the_mounts_surface_example_lowers_identically_in_both_authorings() {
    use super::behavior::{
        shipped_reference_descriptor_from_luau, shipped_reference_descriptor_from_typescript,
    };

    for (export, character) in [
        ("surfaceLimitatorEntity", "surface_limitator"),
        ("surfaceCannonBruteEntity", "surface_cannon_brute"),
    ] {
        let typescript = shipped_reference_descriptor_from_typescript(
            MOUNTS_SURFACE_TS_SRC,
            export,
            "content/dev/scripts/mounts-surface.ts",
        );
        let luau = shipped_reference_descriptor_from_luau(
            MOUNTS_SURFACE_LUAU_SRC,
            export,
            "content/dev/scripts/mounts-surface.luau",
        );
        assert_eq!(
            typescript, luau,
            "{character}: the two authorings lower alike"
        );
        assert_eq!(typescript.canonical_name.as_deref(), Some(character));
    }

    let limitator = shipped_reference_descriptor_from_typescript(
        MOUNTS_SURFACE_TS_SRC,
        "surfaceLimitatorEntity",
        "content/dev/scripts/mounts-surface.ts",
    );
    let mesh = limitator.mesh.as_ref().expect("a mesh");
    let table = mesh.mounts.as_ref().expect("a mount table");
    let items: Vec<&str> = table.iter().map(|entry| entry.item.as_str()).collect();
    assert_eq!(items, ["squad_rifle"], "one entry for the one modal rifle");
    assert_eq!(
        table[0].attachments,
        Some(std::collections::HashMap::from([(
            "hand_r".to_string(),
            "models/ar_4/limitator.gltf".to_string()
        )])),
        "the rifle mounts its bake on `hand_r`"
    );
    assert_eq!(table[0].muzzle_socket, None);
    let behavior = limitator.behavior.as_ref().expect("a behavior");
    for (attack, mode) in [("burst", "rifleBurst"), ("longshot", "rifleLong")] {
        let params = &behavior.attacks[attack];
        assert_eq!(params.weapon.as_deref(), Some("squad_rifle"), "{attack}");
        assert_eq!(params.mode.as_deref(), Some(mode), "{attack}");
    }
    assert!(
        format!("{:?}", behavior.envelope.transitions)
            .contains(postretro_foundation::BRAIN_ATTACKS_HELD_IN_ACTIVITY_INPUT),
        "a row reads the held-shot fact"
    );

    let cannon = shipped_reference_descriptor_from_typescript(
        MOUNTS_SURFACE_TS_SRC,
        "surfaceCannonBruteEntity",
        "content/dev/scripts/mounts-surface.ts",
    );
    let table = cannon.mesh.as_ref().unwrap().mounts.as_ref().unwrap();
    assert_eq!(table.len(), 1);
    assert_eq!(table[0].item, "arm_cannon");
    assert_eq!(table[0].attachments, None);
    assert_eq!(table[0].muzzle_socket.as_deref(), Some("cannon_tip"));
    let shot = &cannon.behavior.as_ref().expect("a behavior").attacks["cannonShot"];
    assert_eq!(shot.weapon.as_deref(), Some("arm_cannon"));
    assert_eq!(shot.mode.as_deref(), Some("cannonShot"));
}

// All eight presence combinations traverse both raw readers and shared native
// validation. Holstered-only weapons remain wieldable and preload their props.
#[test]
fn npc_equipment_mount_shape_combinations_have_equal_twin_ir_and_preload_models() {
    for mask in 0..8 {
        let attachments = mask & 1 != 0;
        let holstered = mask & 2 != 0;
        let muzzle = mask & 4 != 0;
        let mut fields = vec![r#"item: "rifle""#.to_string()];
        if attachments {
            fields.push(r#"attachments: { hand_r: "models/rifle/hand.gltf" }"#.into());
        }
        if holstered {
            fields.push(
                r#"holstered: { spine: "models/rifle/back.gltf", hip: "models/rifle/back.gltf" }"#
                    .into(),
            );
        }
        if muzzle {
            fields.push(r#"muzzleSocket: "cannon_tip""#.into());
        }
        let js_fields = format!("mounts: [{{ {} }}]", fields.join(", "));
        let lua_fields = js_fields
            .replace(": ", " = ")
            .replace('[', "{")
            .replace(']', "}");
        if (muzzle && (attachments || holstered)) || mask == 0 {
            let js = js_error(&js_player(&js_fields));
            let lua = lua_error(&lua_player(&lua_fields));
            assert_eq!(js, lua, "mask {mask}");
            assert!(js.contains("player") && js.contains("mounts[0]"), "{js}");
            assert!(js.contains("muzzleSocket"), "{js}");
            continue;
        }
        let js = eval_js(&js_player(&js_fields), |ctx, value| {
            entity_descriptor_from_js(ctx, value).unwrap()
        });
        let lua = eval_lua(&lua_player(&lua_fields), |value| {
            entity_descriptor_from_lua(value).unwrap()
        });
        assert_eq!(js, lua, "mask {mask}");
        let mesh = js.mesh.unwrap();
        let mount = mesh.mount("rifle").unwrap();
        assert_eq!(mount.attachments.is_some(), attachments);
        assert_eq!(mount.holstered.is_some(), holstered);
        assert_eq!(
            mount.muzzle_socket.as_deref(),
            muzzle.then_some("cannon_tip")
        );
        assert_eq!(mesh.is_builtin_weapon("rifle"), muzzle);
        assert!(!mesh.is_builtin_weapon("unknown"));
        let mut models: Vec<_> = mesh.mount_models().collect();
        models.sort();
        let mut expected = Vec::new();
        if attachments {
            expected.push("models/rifle/hand.gltf");
        }
        if holstered {
            expected.extend(["models/rifle/back.gltf", "models/rifle/back.gltf"]);
        }
        expected.sort();
        assert_eq!(
            models, expected,
            "mask {mask}: all hand and slung models preload, repeats retained"
        );
    }
}

#[test]
fn npc_equipment_holstered_maps_validate_sockets_paths_and_raw_values() {
    for (js_map, lua_map, needle) in [
        ("{}", "{}", "is empty"),
        (
            r#"{ "": "models/a.gltf" }"#,
            r#"{ [""] = "models/a.gltf" }"#,
            "empty socket",
        ),
        (r#"{ back: "" }"#, r#"{ back = "" }"#, "content-relative"),
        (
            r#"{ back: "../a.gltf" }"#,
            r#"{ back = "../a.gltf" }"#,
            "content-relative",
        ),
        (
            r#"{ back: "/models/a.gltf" }"#,
            r#"{ back = "/models/a.gltf" }"#,
            "content-relative",
        ),
        (
            r#"{ back: "C:/models/a.gltf" }"#,
            r#"{ back = "C:/models/a.gltf" }"#,
            "content-relative",
        ),
    ] {
        for hand in [false, true] {
            let js_hand = if hand {
                r#", attachments: { hand_r: "models/hand.gltf" }"#
            } else {
                ""
            };
            let lua_hand = if hand {
                r#", attachments = { hand_r = "models/hand.gltf" }"#
            } else {
                ""
            };
            let js = js_error(&js_player(&format!(
                r#"mounts: [{{item: "rifle", holstered: {js_map}{js_hand}}}]"#
            )));
            let lua = lua_error(&lua_player(&format!(
                r#"mounts = {{{{item = "rifle", holstered = {lua_map}{lua_hand}}}}}"#
            )));
            assert_eq!(js, lua);
            assert!(
                js.contains("player") && js.contains("holstered") && js.contains(needle),
                "{js}"
            );
        }
    }
    for (js_map, lua_map) in [
        ("7", "7"),
        ("() => 1", "function() return 1 end"),
        (r#"{back: 7}"#, r#"{back = 7}"#),
        (r#"{back: () => 1}"#, r#"{back = function() return 1 end}"#),
    ] {
        let js = js_error(&js_player(&format!(
            r#"mounts: [{{item: "rifle", holstered: {js_map}}}]"#
        )));
        let lua = lua_error(&lua_player(&format!(
            r#"mounts = {{{{item = "rifle", holstered = {lua_map}}}}}"#
        )));
        for error in [&js, &lua] {
            assert!(
                error.contains("player") && error.contains("holstered"),
                "{error}"
            );
        }
    }
    let js = eval_js(
        &js_player(
            r#"mounts: [{item: "rifle", attachments: {hand_r: "models/hand.gltf"}, holstered: undefined}]"#,
        ),
        |ctx, value| entity_descriptor_from_js(ctx, value).unwrap(),
    );
    let lua = eval_lua(
        &lua_player(r#"mounts = {{item = "rifle", attachments = {hand_r = "models/hand.gltf"}}}"#),
        |value| entity_descriptor_from_lua(value).unwrap(),
    );
    assert_eq!(js, lua);
    assert!(js.mesh.unwrap().mount("rifle").unwrap().holstered.is_none());
}
