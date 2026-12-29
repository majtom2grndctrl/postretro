//! `components.weaponSpeed` and the weapon switch durations it divides, through
//! both commit gates in both runtimes: first load (`run_mod_init`) and reload
//! (`commit_staged_manifest_result`).
//! See: context/lib/scripting.md §11 · context/lib/entity_model.md §Components

use log::Level;
use postretro_entities::{EntityTypeDescriptor, ScriptCtx};
use postretro_foundation::{IrNode, IrValue, NumberOrIr, WeaponSpeedDescriptor};
use postretro_test_log_capture::LogCapture;
use serde_json::{Value, json};

use super::mod_root_test_fixtures::{ModRoot, luau_table, player_movement, reload, runtime};

fn input(name: &str) -> Value {
    json!({ "op": "input", "name": name })
}

fn plus_one(node: Value) -> Value {
    json!({ "op": "add", "a": node, "b": { "op": "const", "value": 1 } })
}

fn player(speed: Value) -> Value {
    json!({
        "canonicalName": "player",
        "components": { "movement": player_movement(), "weaponSpeed": speed },
    })
}

fn npc_behavior() -> Value {
    json!({
        "initial": "engage", "moveSpeed": 3,
        "activities": { "engage": { "animation": "walk", "motion": "chaseTarget" } },
        "transitions": {},
    })
}

fn npc(name: &str, speed: Value) -> Value {
    json!({
        "canonicalName": name,
        "components": { "behavior": npc_behavior(), "weaponSpeed": speed },
    })
}

fn rifle(components: Value) -> Value {
    let mut weapon = json!({
        "damage": 10, "range": 50, "resolution": "hitscan",
        "primary": { "trigger": "press", "recoveryMs": 100, "steps": [{ "kind": "shot" }] },
    });
    for (key, value) in components["weapon"].as_object().into_iter().flatten() {
        weapon[key] = value.clone();
    }
    let mut merged = components;
    merged["weapon"] = weapon;
    json!({ "canonicalName": "rifle", "components": merged })
}

fn manifest(entities: Vec<Value>) -> Value {
    json!({
        "name": "Speed", "id": "weapon-speed", "version": "1",
        "stores": [{
            "namespace": "stats",
            "schema": {
                "hands": { "type": "number", "default": 0, "perOwner": true, "network": "ownerPrivate" },
                "tempo": { "type": "number", "default": 1 },
                "mood": { "type": "string", "default": "calm" },
            },
        }],
        "entities": entities,
    })
}

/// Run `root` through both gates, each on its own live state.
fn both_gates(root: &ModRoot) -> [(&'static str, Result<(), String>); 2] {
    let ctx = ScriptCtx::new();
    let first = runtime(&ctx)
        .run_mod_init(&root.0)
        .map_err(|error| error.to_string());
    let ctx = ScriptCtx::new();
    let reloaded = reload(&mut runtime(&ctx), &ctx, root);
    [("first load", first), ("reload", reloaded)]
}

/// Each refused entry: its descriptor, name, key path and reason.
fn refused_rows() -> Vec<(Value, &'static str, &'static str, &'static str)> {
    let deep = (0..40).fold(json!({ "op": "const", "value": 1 }), |node, _| {
        plus_one(node)
    });
    // A balanced sum of 129 constants: 257 nodes, 9 deep.
    let mut wide = vec![json!({ "op": "const", "value": 1 }); 129];
    while wide.len() > 1 {
        wide = wide
            .chunks(2)
            .map(|pair| match pair {
                [a, b] => json!({ "op": "add", "a": a, "b": b }),
                last => last[0].clone(),
            })
            .collect();
    }
    let wide = wide.remove(0);
    let on_switch = |value: Value| player(json!({ "switch": value }));
    let on_reload = |value: Value| player(json!({ "reload": value }));
    let switch = "components.weaponSpeed.switch";
    let reload = "components.weaponSpeed.reload";
    let attack = "components.weaponSpeed.attack";
    let less = json!({
        "op": "lt", "a": { "op": "const", "value": 1 }, "b": { "op": "const", "value": 2 },
    });
    vec![
        (
            on_switch(input("player.health")),
            "player",
            switch,
            "engine per-player slot",
        ),
        (
            on_reload(input("player.defense.shield")),
            "player",
            reload,
            "engine per-player slot",
        ),
        (
            on_switch(input("@defense.shield")),
            "player",
            switch,
            "`@defense.shield` is not readable",
        ),
        (
            on_switch(input("player.inLifeState:down")),
            "player",
            switch,
            "engine per-player slot",
        ),
        (
            on_reload(input("stats.mood")),
            "player",
            reload,
            "neither a number nor a boolean slot",
        ),
        (
            on_reload(input("@pair.distance")),
            "player",
            reload,
            "`@pair.distance` is not readable",
        ),
        (
            on_switch(json!({ "op": "input", "name": "stats.hands", "owner": "@player" })),
            "player",
            switch,
            "byPlayer",
        ),
        (
            on_reload(less.clone()),
            "player",
            reload,
            "must produce a number",
        ),
        (
            on_switch(input("nope.value")),
            "player",
            switch,
            "names no store slot",
        ),
        (on_reload(plus_one(less)), "player", reload, "type mismatch"),
        (on_switch(deep), "player", switch, "depth 32"),
        (on_reload(wide), "player", reload, "256 nodes"),
        (
            on_reload(json!({ "op": "warp" })),
            "player",
            reload,
            "not a recognizable runtime expression",
        ),
        (
            on_switch(json!(0.05)),
            "player",
            switch,
            "finite value in [0.1, 10]",
        ),
        (
            on_reload(json!(10.5)),
            "player",
            reload,
            "finite value in [0.1, 10]",
        ),
        (
            player(json!({ "attack": 0.05 })),
            "player",
            attack,
            "finite value in [0.1, 10]",
        ),
        (
            player(json!({ "attack": input("player.health") })),
            "player",
            attack,
            "engine per-player slot",
        ),
        (
            npc("guard", json!({ "attack": input("stats.hands") })),
            "guard",
            attack,
            "per-owner slot `stats.hands`",
        ),
        (
            npc("guard", json!({ "switch": plus_one(input("stats.hands")) })),
            "guard",
            switch,
            "per-owner slot `stats.hands`",
        ),
        (
            rifle(json!({ "weaponSpeed": { "switch": 1.25 } })),
            "rifle",
            "components.weaponSpeed",
            "belongs on the wielder",
        ),
    ]
}

#[test]
fn weapon_speed_refusals_name_descriptor_and_entry() {
    for lua in [false, true] {
        for (entity, name, path, reason) in refused_rows() {
            let root = ModRoot::new(&manifest(vec![entity]), lua);
            for (gate, outcome) in both_gates(&root) {
                let context = format!("lua={lua} {gate} `{path}` `{reason}`");
                let error = outcome.expect_err(&context);
                assert!(
                    error.contains(&format!("descriptor `{name}`")),
                    "{context}: {error}"
                );
                assert!(error.contains(path), "{context}: {error}");
                assert!(error.contains(reason), "{context}: {error}");
                // "player" and `byPlayer` themselves contain "layer".
                assert!(
                    !error.to_lowercase().replace("player", "").contains("layer"),
                    "{context} calls the entry a layer parameter: {error}"
                );
            }
        }
        // The same reads are fine where they belong.
        let accepted = manifest(vec![
            player(json!({
                "switch": plus_one(input("stats.hands")),
                "reload": plus_one(input("@state.rage")),
                "attack": plus_one(input("stats.hands")),
            })),
            npc(
                "guard",
                json!({ "switch": input("stats.tempo"), "attack": 1.5 }),
            ),
        ]);
        for (gate, outcome) in both_gates(&ModRoot::new(&accepted, lua)) {
            outcome.unwrap_or_else(|error| panic!("lua={lua} {gate}: {error}"));
        }
    }
}

#[test]
fn lower_and_raise_reject_60001() {
    for lua in [false, true] {
        for field in ["lowerMs", "raiseMs"] {
            for (value, loads) in [(60_000, true), (60_001, false)] {
                let mut weapon = json!({});
                weapon[field] = json!(value);
                let root = ModRoot::new(&manifest(vec![rifle(json!({ "weapon": weapon }))]), lua);
                for (gate, outcome) in both_gates(&root) {
                    let context = format!("lua={lua} {gate} {field}={value}");
                    if loads {
                        outcome.unwrap_or_else(|error| panic!("{context}: {error}"));
                        continue;
                    }
                    let error = outcome.expect_err(&context);
                    let reason = format!(
                        "descriptor `rifle`: `components.weapon.{field}` must be at most 60000"
                    );
                    assert!(error.contains(&reason), "{context}: {error}");
                }
            }
        }
    }
}

#[test]
fn npc_reload_speed_warns_once() {
    const ENTRY: &str = "components.weaponSpeed.reload";
    const WARNING: &str = "descriptor `guard`: `components.weaponSpeed.reload` has no effect";
    // An enemy's own `movement` block does not make it a player.
    let mut guard = npc("guard", json!({ "switch": 1.25, "reload": 2 }));
    guard["components"]["movement"] = json!({ "slopes": { "climbAngle": 40 } });
    let manifest = manifest(vec![
        player(json!({ "reload": 2 })),
        guard,
        npc("scout", json!({ "switch": 1.25 })),
    ]);
    for lua in [false, true] {
        let root = ModRoot::new(&manifest, lua);
        let ctx = ScriptCtx::new();
        let mut runtime = runtime(&ctx);
        let capture = LogCapture::start();
        runtime
            .run_mod_init(&root.0)
            .unwrap_or_else(|error| panic!("lua={lua}: {error}"));
        // Starting the watcher builds the manifest again for its dependencies.
        runtime.seed_active_mod_init_dependencies(&root.0);
        capture.assert_logged_once(Level::Warn, WARNING);
        capture.assert_logged_once(Level::Warn, ENTRY);

        capture.clear();
        reload(&mut runtime, &ctx, &root).unwrap_or_else(|error| panic!("lua={lua}: {error}"));
        capture.assert_logged_once(Level::Warn, WARNING);
        capture.assert_logged_once(Level::Warn, ENTRY);
        let registry = ctx.data_registry.borrow();
        let guard = find(&registry.entities, "guard");
        assert_eq!(
            guard.weapon_speed.as_ref().unwrap().reload,
            Some(NumberOrIr::Literal(2.0)),
            "the entry still loads"
        );
    }
}

fn find<'a>(entities: &'a [EntityTypeDescriptor], name: &str) -> &'a EntityTypeDescriptor {
    entities
        .iter()
        .find(|entity| entity.canonical_name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("{name} is declared"))
}

const SURFACE_EXAMPLE_TS: &str = r#"
import { defineEntity, defineMod, defineStore, read, runtime, state } from "postretro";

export const skills = defineStore({
  quickHands: { type: "number", default: 0, range: [0, 1], perOwner: true, persist: true, network: "ownerPrivate" },
  quickReload: { type: "number", default: 0, range: [0, 1], perOwner: true, persist: true, network: "ownerPrivate" },
});

export const player = defineEntity({
  canonicalName: "player",
  components: {
    movement: MOVEMENT,
    weaponSpeed: {
      switch: read(skills.quickHands).plus(1),   // 1 to 2: up to twice as fast
      reload: read(skills.quickReload).plus(1),
    },
  },
});

// A number; reload omitted is 1.
export const veteran = defineEntity({
  canonicalName: "veteran",
  components: { behavior: BEHAVIOR, weaponSpeed: { switch: 1.25 } },
});

const frenzied = defineEntity({
  canonicalName: "frenzied",
  components: {
    movement: MOVEMENT,
    weaponSpeed: { switch: state("x"), reload: runtime.add(state("x"), 1) },
  },
});

export default defineMod({
  name: "Speed", id: "weapon-speed", version: "1",
  stores: [skills], entities: [player, veteran, frenzied],
});
"#;

const SURFACE_EXAMPLE_LUAU: &str = r#"
local skills = defineStore("skills", {
  quickHands = { type = "number", default = 0, range = { 0, 1 }, perOwner = true, persist = true, network = "ownerPrivate" },
  quickReload = { type = "number", default = 0, range = { 0, 1 }, perOwner = true, persist = true, network = "ownerPrivate" },
})

local player = defineEntity({
  canonicalName = "player",
  components = {
    movement = MOVEMENT,
    weaponSpeed = {
      switch = read(skills.quickHands):plus(1),
      reload = read(skills.quickReload):plus(1),
    },
  },
})

local veteran = defineEntity({
  canonicalName = "veteran",
  components = { behavior = BEHAVIOR, weaponSpeed = { switch = 1.25 } },
})

local frenzied = defineEntity({
  canonicalName = "frenzied",
  components = {
    movement = MOVEMENT,
    weaponSpeed = { switch = state("x"), reload = runtime.add(state("x"), 1) },
  },
})

return defineMod({
  name = "Speed", id = "weapon-speed", version = "1",
  stores = { skills }, entities = { player, veteran, frenzied },
})
"#;

// The `weaponSpeed` scripting example, and the bare per-entity reads, through
// the shipped SDK: a fluent ref keeps its node outside the object, so only
// `defineEntity`'s lowering carries it into the manifest.
#[test]
fn weapon_speed_scripting_example_loads_to_the_same_descriptors_in_ts_and_luau() {
    let source = ModRoot::with_script(
        "start-script.ts",
        &SURFACE_EXAMPLE_TS
            .replace("MOVEMENT", &player_movement().to_string())
            .replace("BEHAVIOR", &npc_behavior().to_string()),
    );
    let entry = std::fs::canonicalize(source.0.join("start-script.ts")).unwrap();
    let bundled = postretro_script_compiler::bundle_entry(&entry).expect("the example bundles");
    let ts = ModRoot::with_script("start-script.js", &bundled);
    let luau = ModRoot::with_script(
        "start-script.luau",
        &SURFACE_EXAMPLE_LUAU
            .replace("MOVEMENT", &luau_table(&player_movement()))
            .replace("BEHAVIOR", &luau_table(&npc_behavior())),
    );

    let loaded = [("ts", &ts), ("luau", &luau)].map(|(language, root)| {
        let ctx = ScriptCtx::new();
        let mut runtime = runtime(&ctx);
        runtime
            .run_mod_init(&root.0)
            .unwrap_or_else(|error| panic!("{language} first load: {error}"));
        let first = runtime.mod_manifest().unwrap().entities.clone();
        reload(&mut runtime, &ctx, root)
            .unwrap_or_else(|error| panic!("{language} reload: {error}"));
        for name in ["player", "veteran", "frenzied"] {
            assert_eq!(
                find(&ctx.data_registry.borrow().entities, name).weapon_speed,
                find(&first, name).weapon_speed,
                "{language}: both gates carry the block"
            );
        }
        first
    });
    assert_eq!(loaded[0], loaded[1]);

    let read = |name: &str| IrNode::Input {
        name: name.to_string(),
        owner: None,
    };
    let read_plus_one = |name: &str| {
        Some(NumberOrIr::Ir(IrNode::Add {
            a: Box::new(read(name)),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(1.0),
            }),
        }))
    };
    for (name, switch, reload) in [
        (
            "player",
            read_plus_one("skills.quickHands"),
            read_plus_one("skills.quickReload"),
        ),
        ("veteran", Some(NumberOrIr::Literal(1.25)), None),
        (
            "frenzied",
            Some(NumberOrIr::Ir(read("@state.x"))),
            read_plus_one("@state.x"),
        ),
    ] {
        assert_eq!(
            find(&loaded[0], name).weapon_speed,
            Some(WeaponSpeedDescriptor {
                switch,
                reload,
                attack: None,
            }),
            "{name}"
        );
    }
}
