//! What an item gives, authored through the shipped SDK in both languages.
//! See: context/lib/items.md §2 · context/lib/scripting.md §7

use postretro_entities::ScriptCtx;
use postretro_foundation::defense::HandleRef;
use postretro_foundation::{
    AuthoredHandle, Credits, GiveDescriptor, IrNode, IrValue, NumberOrIr, TouchableDescriptor,
};

use super::mod_root_test_fixtures::{ModRoot, reload, runtime};

pub(super) const WEAPON: &str = r#"{
  "damage": 10, "range": 64, "resolution": "hitscan",
  "primary": { "trigger": "press", "recoveryMs": 100, "steps": [{ "kind": "shot" }] }
}"#;

const ITEMS_TS: &str = r#"
import {
  defineDefenseLayer, defineEntity, defineMod, defineResource, defineStore, getGameState, read,
} from "postretro";

const { player } = getGameState();
const skills = defineStore("skills", {
  xp: { type: "number", default: 0, range: [0, 1000], perOwner: true, network: "ownerPrivate" },
});
const shells = defineResource("shells", { max: 50 });
const armor = defineDefenseLayer("armor");

const shotgun = defineEntity({
  canonicalName: "shotgun",
  components: {
    weapon: WEAPON,
    touchable: { ifOwned: [shells.amount(8)], takeWhen: true },
  },
});
const supplies = {
  gives: [
    player.health.amount(25),
    armor.amount(read(skills.xp).times(2)),
    shells.amount(read(shells.max).minus(read(shells.current))),
    skills.xp.amount(10),
    shotgun,
  ],
  takeWhen: read(player.health).lt(50),
  credits: "everyone" as const,
};
const crate = defineEntity({ canonicalName: "crate", components: { touchable: supplies } });
// A list, and an entity built from another's components, may be used again.
const chest = defineEntity({ canonicalName: "chest", components: { touchable: supplies } });
const copy = defineEntity({ ...crate, canonicalName: "copy" });
// `defineEntity` lowers a rule that stands without any gives.
const key = defineEntity({
  canonicalName: "key",
  components: { touchable: { takeWhen: read(skills.xp).ge(100) } },
});

export default defineMod({
  name: "Items", id: "items", version: "1",
  stores: [skills], resources: [shells], defenseLayers: [armor],
  entities: [shotgun, crate, chest, copy, key],
});
"#;

const ITEMS_LUAU: &str = r#"
local player = getGameState().player
local skills = defineStore("skills", {
  xp = { type = "number", default = 0, range = { 0, 1000 }, perOwner = true, network = "ownerPrivate" },
})
local shells = defineResource("shells", { max = 50 })
local armor = defineDefenseLayer("armor")

local shotgun = defineEntity({
  canonicalName = "shotgun",
  components = {
    weapon = WEAPON,
    touchable = { ifOwned = { shells:amount(8) }, takeWhen = true },
  },
})
local supplies = {
  gives = {
    player.health:amount(25),
    armor:amount(read(skills.xp):times(2)),
    shells:amount(read(shells.max):minus(read(shells.current))),
    skills.xp:amount(10),
    shotgun,
  },
  takeWhen = read(player.health):lt(50),
  credits = "everyone",
}
local crate = defineEntity({ canonicalName = "crate", components = { touchable = supplies } })
local chest = defineEntity({ canonicalName = "chest", components = { touchable = supplies } })
local copied = table.clone(crate)
copied.canonicalName = "copy"
local copy = defineEntity(copied)
local key = defineEntity({
  canonicalName = "key",
  components = { touchable = { takeWhen = read(skills.xp):ge(100) } },
})

return defineMod({
  name = "Items", id = "items", version = "1",
  stores = { skills }, resources = { shells }, defenseLayers = { armor },
  entities = { shotgun, crate, chest, copy, key },
})
"#;

pub(super) fn bundled(source: &str) -> ModRoot {
    let authored = ModRoot::with_script("start-script.ts", source);
    let entry = std::fs::canonicalize(authored.0.join("start-script.ts")).unwrap();
    let script = postretro_script_compiler::bundle_entry(&entry).expect("the script bundles");
    ModRoot::with_script("start-script.js", &script)
}

pub(super) fn luau(source: &str) -> ModRoot {
    ModRoot::with_script("start-script.luau", source)
}

/// JSON as a Luau table.
pub(super) fn luau_weapon() -> String {
    super::mod_root_test_fixtures::luau_table(&serde_json::from_str(WEAPON).unwrap())
}

#[test]
fn every_handle_makes_its_entry_and_a_weapon_lists_itself_in_ts_and_luau() {
    let roots = [
        ("ts", bundled(&ITEMS_TS.replace("WEAPON", WEAPON))),
        ("luau", luau(&ITEMS_LUAU.replace("WEAPON", &luau_weapon()))),
    ];
    let input = |name: &str| IrNode::Input {
        name: name.to_string(),
        owner: None,
    };
    let number = |value: f32| IrNode::Const {
        value: IrValue::Number(value),
    };
    let shells = || {
        AuthoredHandle::from_handle(&HandleRef::Resource {
            name: "shells".to_string(),
        })
    };
    let supplies = TouchableDescriptor {
        gives: vec![
            GiveDescriptor::Health {
                amount: NumberOrIr::Literal(25.0),
            },
            GiveDescriptor::Layer {
                layer: AuthoredHandle::from_handle(&HandleRef::DefenseLayer {
                    name: "armor".to_string(),
                }),
                amount: NumberOrIr::Ir(IrNode::Mul {
                    a: Box::new(input("skills.xp")),
                    b: Box::new(number(2.0)),
                }),
            },
            GiveDescriptor::Resource {
                resource: shells(),
                amount: NumberOrIr::Ir(IrNode::Sub {
                    a: Box::new(input("player.resource.shells.max")),
                    b: Box::new(input("player.resource.shells")),
                }),
            },
            GiveDescriptor::Slot {
                slot: "skills.xp".to_string(),
                amount: NumberOrIr::Literal(10.0),
            },
            GiveDescriptor::Weapon {
                weapon: "shotgun".to_string(),
            },
        ],
        take_when: Some(IrNode::Lt {
            a: Box::new(input("player.health")),
            b: Box::new(number(50.0)),
        }),
        credits: Credits::Everyone,
        ..TouchableDescriptor::default()
    };
    let expected = [
        (
            "shotgun",
            TouchableDescriptor {
                if_owned: Some(vec![GiveDescriptor::Resource {
                    resource: shells(),
                    amount: NumberOrIr::Literal(8.0),
                }]),
                take_when: Some(IrNode::Const {
                    value: IrValue::Bool(true),
                }),
                ..TouchableDescriptor::default()
            },
        ),
        ("crate", supplies.clone()),
        ("chest", supplies.clone()),
        ("copy", supplies),
        (
            "key",
            TouchableDescriptor {
                take_when: Some(IrNode::Ge {
                    a: Box::new(input("skills.xp")),
                    b: Box::new(number(100.0)),
                }),
                ..TouchableDescriptor::default()
            },
        ),
    ];
    for (language, root) in &roots {
        let ctx = ScriptCtx::new();
        let mut runtime = runtime(&ctx);
        runtime
            .run_mod_init(&root.0)
            .unwrap_or_else(|error| panic!("{language} first load: {error}"));
        let first = runtime.mod_manifest().unwrap().entities.clone();
        reload(&mut runtime, &ctx, root)
            .unwrap_or_else(|error| panic!("{language} reload: {error}"));
        let registry = ctx.data_registry.borrow();
        for (gate, entities) in [("first load", &first), ("reload", &registry.entities)] {
            for (name, touchable) in &expected {
                let entity = entities
                    .iter()
                    .find(|entity| entity.canonical_name.as_deref() == Some(name))
                    .unwrap_or_else(|| panic!("{language} {gate}: {name} is declared"));
                assert_eq!(
                    entity.touchable.as_ref(),
                    Some(touchable),
                    "{language} {gate}: {name}"
                );
            }
        }
    }
}

#[test]
fn an_entity_that_is_not_a_weapon_in_gives_and_a_weapon_in_if_owned_are_refused() {
    for (touchable_ts, touchable_luau, path) in [
        (
            "touchable: { gives: [prop] }",
            "touchable = { gives = { prop } }",
            "components.touchable.gives[0]",
        ),
        (
            "weapon: WEAPON, touchable: { ifOwned: [gun] }",
            "weapon = WEAPON, touchable = { ifOwned = { gun } }",
            "components.touchable.ifOwned[0]",
        ),
    ] {
        let ts = format!(
            r#"import {{ defineEntity, defineMod }} from "postretro";
const prop = defineEntity({{ canonicalName: "prop", components: {{ mesh: {{ model: "prop.glb" }} }} }});
const gun = defineEntity({{ canonicalName: "gun", components: {{ weapon: WEAPON }} }});
const item = defineEntity({{ canonicalName: "item", components: {{ {touchable_ts} }} }});
export default defineMod({{ name: "Items", id: "items", version: "1", entities: [prop, gun, item] }});"#
        );
        let lua = format!(
            r#"local prop = defineEntity({{ canonicalName = "prop", components = {{ mesh = {{ model = "prop.glb" }} }} }})
local gun = defineEntity({{ canonicalName = "gun", components = {{ weapon = WEAPON }} }})
local item = defineEntity({{ canonicalName = "item", components = {{ {touchable_luau} }} }})
return defineMod({{ name = "Items", id = "items", version = "1", entities = {{ prop, gun, item }} }})"#
        );
        for (language, root) in [
            ("ts", bundled(&ts.replace("WEAPON", WEAPON))),
            ("luau", luau(&lua.replace("WEAPON", &luau_weapon()))),
        ] {
            let error = runtime(&ScriptCtx::new())
                .run_mod_init(&root.0)
                .expect_err("the list must reject")
                .to_string();
            assert!(error.contains(path), "{language}: {error}");
        }
    }
}

#[test]
fn resource_options_that_are_no_object_are_refused_in_ts_and_luau() {
    let ts = |options: &str| {
        bundled(&format!(
            r#"import {{ defineMod, defineResource }} from "postretro";
const shells = defineResource("shells", {options} as never);
export default defineMod({{ name: "Items", id: "items", version: "1", resources: [shells] }});"#
        ))
    };
    let lua = |options: &str| {
        luau(&format!(
            r#"local shells = defineResource("shells", {options})
return defineMod({{ name = "Items", id = "items", version = "1", resources = {{ shells }} }})"#
        ))
    };
    for root in [ts("50"), ts("[50]"), ts("\"50\""), lua("50"), lua("\"50\"")] {
        let error = runtime(&ScriptCtx::new())
            .run_mod_init(&root.0)
            .expect_err("a limit is not options")
            .to_string();
        assert!(
            error.contains("defineResource") && error.contains("options must be"),
            "{error}"
        );
    }
    for root in [
        ts("undefined"),
        ts("{ max: 50 }"),
        lua("nil"),
        lua("{ max = 50 }"),
    ] {
        runtime(&ScriptCtx::new())
            .run_mod_init(&root.0)
            .unwrap_or_else(|error| panic!("{error}"));
    }
}
