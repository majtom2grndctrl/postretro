//! The worked example of items, ammo and money, as a mod in TypeScript and in
//! Luau: both declare the same things, load without a complaint, and every item
//! and sale of theirs goes the way the example says.
//! See: context/lib/testing_guide.md · context/lib/items.md · docs/scripting-reference.md (Items)

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use glam::Vec3;
use postretro_entities::components::defense_layers::DefenseLayersComponent;
use postretro_entities::components::health::{
    DamageContext, DamageProducer, apply_damage_with_context,
};
use postretro_entities::{ComponentKind, EntityId, ScriptCtx};
use postretro_foundation::DamagePayload;
use postretro_level_format::data_script::DataScriptSection;
use postretro_level_loader::LevelWorld;
use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
use postretro_scripting_core::runtime::{ModManifestResult, ScriptRuntime, ScriptRuntimeConfig};
use postretro_test_log_capture::LogCapture;

use super::item_level_fixture_tests::{AWAY, carries, frames_until_back, place, point, set_health};
use super::item_play_fixture_tests::Play;
use super::level_host::Level;
use super::map_groups_test_map::{RoomMap, box_brush, load};
use crate::scripting::primitives::register_all;

const EXAMPLE: &str = "scripts/pickups-surface";

fn dev_content() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/dev")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Language {
    TypeScript,
    Luau,
}

const BOTH: [Language; 2] = [Language::TypeScript, Language::Luau];

/// An enemy beside the example, for a test that kills one.
const PREY_TS: &str = r#"
import { defineEntity } from "postretro";
import example from "./scripts/pickups-surface/mod";
const prey = defineEntity({
  canonicalName: "prey",
  components: {
    health: { max: 10 },
    behavior: {
      initial: "idle", moveSpeed: 3, transitions: {},
      activities: { idle: { animation: "idle", motion: "hold" } },
    },
  },
});
export default { ...example, entities: [...example.entities!, prey] };
"#;
const PREY_LUAU: &str = r#"
local Postretro = require("postretro")
local mod = table.clone(require("./scripts/pickups-surface/mod.luau"))
mod.entities = table.clone(mod.entities)
table.insert(mod.entities, Postretro.defineEntity({
  canonicalName = "prey",
  components = {
    health = { max = 10 },
    behavior = {
      initial = "idle", moveSpeed = 3, transitions = {},
      activities = { idle = { animation = "idle", motion = "hold" } },
    },
  },
}))
return mod
"#;

/// What a level of the example holds beside its items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Enemies {
    None,
    Prey,
}

/// The example alone in a mod root, with the identity ledger it ships.
fn mod_root(language: Language, enemies: Enemies) -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("temp mod root");
    let copy = |file: &str| {
        let to = root.path().join(file);
        std::fs::create_dir_all(to.parent().unwrap()).unwrap();
        std::fs::copy(dev_content().join(file), to).unwrap_or_else(|error| {
            panic!("content/dev/{file} copies: {error}");
        });
    };
    std::fs::copy(
        dev_content().join(EXAMPLE).join("identity.json"),
        root.path().join("identity.json"),
    )
    .expect("the example's ledger copies");
    match language {
        Language::TypeScript => {
            let entry = match enemies {
                Enemies::None => dev_content().join(EXAMPLE).join("mod.ts"),
                Enemies::Prey => {
                    copy("scripts/defenses.ts");
                    for file in ["items", "shop", "hud", "mod"] {
                        copy(&format!("{EXAMPLE}/{file}.ts"));
                    }
                    let entry = root.path().join("with-prey.ts");
                    std::fs::write(&entry, PREY_TS).unwrap();
                    entry
                }
            };
            let bundle = postretro_script_compiler::bundle_entry(&entry).expect("the mod bundles");
            std::fs::write(root.path().join("start-script.js"), bundle).unwrap();
        }
        Language::Luau => {
            copy("scripts/defenses.luau");
            for file in ["items", "shop", "hud", "mod"] {
                copy(&format!("{EXAMPLE}/{file}.luau"));
            }
            let entry = match enemies {
                Enemies::None => format!("return require(\"./{EXAMPLE}/mod.luau\")\n"),
                Enemies::Prey => PREY_LUAU.to_owned(),
            };
            std::fs::write(root.path().join("start-script.luau"), entry).unwrap();
        }
    }
    root
}

fn level_script(language: Language) -> DataScriptSection {
    let scripts = dev_content().join(EXAMPLE);
    let (source, source_path) = match language {
        Language::TypeScript => (
            postretro_script_compiler::bundle_entry(&scripts.join("level.ts"))
                .expect("level.ts bundles"),
            "level.js",
        ),
        Language::Luau => (
            std::fs::read_to_string(scripts.join("level.luau")).expect("level.luau reads"),
            "level.luau",
        ),
    };
    DataScriptSection {
        compiled_bytes: source.into_bytes(),
        source_path: source_path.to_owned(),
    }
}

/// What boot makes of the mod, its saved values' identity checked.
fn manifest(language: Language) -> ModManifestResult {
    let ctx = ScriptCtx::new();
    let mut primitives = PrimitiveRegistry::new();
    register_all(&mut primitives, ctx.clone());
    let config = ScriptRuntimeConfig::default();
    assert!(!config.skip_identity_enforcement, "fixture: as at boot");
    let mut runtime = ScriptRuntime::new(&primitives, &config, &ctx).expect("a script runtime");
    runtime
        .run_mod_init(mod_root(language, Enemies::None).path())
        .unwrap_or_else(|error| panic!("{language:?} initializes: {error}"));
    runtime.mod_manifest().expect("mod init commits").clone()
}

const MEDKIT: [i32; 2] = [64, 96];
const CASH: [i32; 2] = [192, 96];
const FIELD_KIT: [i32; 2] = [320, 96];
const SHOTGUN: [i32; 2] = [448, 96];
const PLASMA_RIFLE: [i32; 2] = [576, 96];
const KEY: [i32; 2] = [704, 96];
const CRATE: [i32; 2] = [64, -96];
const ARENA_MEDKIT: [i32; 2] = [192, -96];
const COUNTER: [i32; 2] = [320, -96];
const MACHINE: [i32; 2] = [448, -96];
const VAULT_PLATE: [i32; 2] = [576, -96];

/// Two of them, where the player goes nowhere near.
const PREY: [[i32; 2]; 2] = [[704, -96], [704, -32]];

/// An item's classname, its place, and its keys.
type Placed = (
    &'static str,
    [i32; 2],
    &'static [(&'static str, &'static str)],
);

/// A room with everything the example's level script looks for.
fn room(enemies: Enemies) -> LevelWorld {
    static QUIET: OnceLock<Vec<u8>> = OnceLock::new();
    static HUNTED: OnceLock<Vec<u8>> = OnceLock::new();
    let compiled = match enemies {
        Enemies::None => &QUIET,
        Enemies::Prey => &HUNTED,
    };
    let bytes = compiled.get_or_init(|| {
        let mut map = RoomMap::for_copies(6);
        let items: [Placed; 8] = [
            ("medkit", MEDKIT, &[("_tags", "medkit")]),
            ("cash_stack", CASH, &[("_tags", "cash")]),
            ("field_kit", FIELD_KIT, &[("_tags", "field_kit")]),
            ("shotgun", SHOTGUN, &[("_tags", "shotgun")]),
            ("plasma_rifle", PLASMA_RIFLE, &[("_tags", "plasma_rifle")]),
            ("cash_stack", KEY, &[("_tags", "vault_key")]),
            (
                "cash_stack",
                CRATE,
                &[("_tags", "crate"), ("on_taken", "refill")],
            ),
            ("medkit", ARENA_MEDKIT, &[("_tags", "arena_health")]),
        ];
        for (item, at, keys) in items {
            place(
                &mut map,
                "item_spawn",
                at,
                &[&[("item", item)], keys].concat(),
            );
        }
        for (tag, [x, y]) in [
            ("shop", COUNTER),
            ("vending", MACHINE),
            ("vault_plate", VAULT_PLATE),
        ] {
            map.entity(
                &[
                    ("classname", "trigger_volume"),
                    ("activation", "touch"),
                    ("fire_mode", "multiple"),
                    ("rearm_ms", "0"),
                    ("_tags", tag),
                ],
                &box_brush([x - 16, y - 16, 0], [x + 16, y + 16, 48]),
            );
        }
        map.door(5, "", "vault_door", false, 64);
        if enemies == Enemies::Prey {
            for at in PREY {
                place(&mut map, "prey", at, &[("_tags", "enemy")]);
            }
        }
        map.compile_bytes()
    });
    load(bytes)
}

fn start(language: Language) -> Play {
    start_with(language, Enemies::None)
}

fn start_with(language: Language, enemies: Enemies) -> Play {
    let mut world = room(enemies);
    world.data_script = Some(level_script(language));
    Play::in_level(Level::install_mod_at(
        mod_root(language, enemies).path(),
        world,
        false,
    ))
}

#[test]
fn the_example_declares_the_same_in_both_languages_and_loads_without_a_warning() {
    let log = LogCapture::start();
    let [ts, luau] = BOTH.map(manifest);
    let names: Vec<_> = ts
        .entities
        .iter()
        .map(|entity| entity.canonical_name.as_deref().unwrap_or("?"))
        .collect();
    assert_eq!(
        names,
        [
            "medkit",
            "cash_stack",
            "field_kit",
            "shotgun",
            "plasma_rifle",
            "player",
            "fists"
        ],
        "the example's, and the fists every mod has"
    );
    assert!(ts.entities == luau.entities, "entities differ");
    assert_eq!(ts.defense, luau.defense);
    assert_eq!(ts.resources, luau.resources);
    assert_eq!(ts.store_declarations, luau.store_declarations);
    assert_eq!(ts.transactions, luau.transactions);
    assert_eq!(ts.player_requests, luau.player_requests);
    assert_eq!(ts.reactions, luau.reactions);
    assert_eq!(ts.player_events, luau.player_events);
    assert_eq!(ts.events, luau.events);
    assert_eq!(ts.default_npc_life_states, luau.default_npc_life_states);
    assert_eq!(ts.dropped_wieldables, luau.dropped_wieldables);
    assert_eq!(ts.input, luau.input);
    assert_eq!(ts.ui_trees, luau.ui_trees);

    let [ts, luau] = BOTH.map(|language| start(language).level.wire);
    assert!(ts.is_some(), "the level script runs");
    assert_eq!(ts, luau);
    let warnings: Vec<String> = log
        .records()
        .into_iter()
        // The level loader speaks of this test's own room.
        .filter(|record| !record.target.starts_with("postretro_level_loader"))
        .filter(|record| record.level <= log::Level::Warn)
        .map(|record| record.message)
        .collect();
    assert!(warnings.is_empty(), "{warnings:#?}");
}

fn armour(play: &Play) -> f32 {
    let registry = play.level.ctx.registry.borrow();
    let layers = registry
        .get_component::<DefenseLayersComponent>(play.level.pawn)
        .unwrap();
    layers.layers[0].value
}

#[test]
fn every_item_of_the_example_is_taken_as_it_says() {
    for language in BOTH {
        let mut play = start(language);
        assert_eq!(play.counts(["shells", "plasma"]), [16, 100], "{language:?}");

        // A medkit stays on the floor at full health.
        play.go(MEDKIT);
        assert!(play.lies_at("medkit"), "{language:?}");
        assert_eq!(play.slot("pickups.skills.xp"), 0.0, "{language:?}");
        set_health(&play.level, 50.0);
        play.level.run(2);
        assert!(!play.lies_at("medkit"), "{language:?}");
        assert_eq!(play.health(), 75.0, "{language:?}");
        // Every pickup teaches something.
        assert_eq!(play.slot("pickups.skills.xp"), 10.0, "{language:?}");

        play.go(CASH);
        assert!(!play.lies_at("cash"), "{language:?}");
        assert_eq!(play.counts(["cash"]), [10], "{language:?}");

        // A key with something waiting for whoever takes it. Armour stops it.
        assert_eq!(armour(&play), 100.0, "{language:?}");
        play.go(KEY);
        assert_eq!((armour(&play), play.health()), (95.0, 75.0), "{language:?}");

        // A field kit waits for a press, and for less than half health.
        play.go(FIELD_KIT);
        set_health(&play.level, 50.0);
        play.press_use();
        assert!(play.lies_at("field_kit"), "{language:?}");
        set_health(&play.level, 49.0);
        play.level.run(2);
        assert!(play.lies_at("field_kit"), "{language:?}: nobody pressed");
        play.press_use();
        assert!(!play.lies_at("field_kit"), "{language:?}");
        assert_eq!(
            (armour(&play), play.health()),
            (100.0, 100.0),
            "{language:?}"
        );

        // A second shotgun is shells.
        play.go(SHOTGUN);
        assert!(play.lies_at("shotgun"), "{language:?}: nobody pressed");
        play.press_use();
        assert!(!play.lies_at("shotgun"), "{language:?}");
        assert_eq!(carries(&play.level, "shotgun"), 1, "{language:?}");
        assert_eq!(play.counts(["shells"]), [24], "{language:?}");

        // A crate that never runs out.
        for cash in [30, 40, 50] {
            play.come_back_to(CRATE);
            assert!(play.counts(["cash"]) >= [cash], "{language:?}");
        }
        play.go(AWAY);
        assert!(play.lies_at("crate"), "{language:?}");
    }
}

#[test]
fn the_plasma_rifle_spends_five_a_shot_and_its_plasma_comes_back() {
    for language in BOTH {
        let mut play = start(language);
        play.go(PLASMA_RIFLE);
        play.press_use();
        assert_eq!(carries(&play.level, "plasma_rifle"), 1, "{language:?}");
        play.go(AWAY);
        play.level.select_slot = Some(1);
        play.level.run(30);

        play.shoot();
        assert_eq!(play.counts(["plasma", "shells"]), [95, 16], "{language:?}");
        // Nothing for 600 ms, then 25 a second.
        play.level.run(34);
        assert_eq!(play.counts(["plasma"]), [95], "{language:?}");
        play.level.run(20);
        assert_eq!(play.counts(["plasma"]), [100], "{language:?}");
    }
}

#[test]
fn the_shops_counter_sells_what_its_menu_says_to_who_stands_there() {
    for language in BOTH {
        let mut play = start(language);
        play.hold("cash", 1000);
        play.hold("shells", 16);
        play.go(COUNTER);
        play.level.app.dispatch_system_commands();
        assert_eq!(play.menu().as_deref(), Some("shop"), "{language:?}");

        let both = ["cash", "shells"];
        play.press_button("shop", "buyShells");
        assert_eq!(play.counts(both), [950, 24], "{language:?}");
        play.press_button("shop", "sellShells");
        assert_eq!(play.counts(both), [975, 16], "{language:?}");
        // It is in hand already, so it is shells again.
        play.press_button("shop", "buyShotgun");
        assert_eq!(play.counts(both), [575, 24], "{language:?}");
        set_health(&play.level, 40.0);
        play.press_button("shop", "buyFieldKit");
        assert_eq!(play.counts(both), [455, 24], "{language:?}");
        assert_eq!(play.health(), 100.0, "{language:?}");

        // Vigor costs more each time, and raises the health limit.
        play.set_slot("pickups.skills.xp", 250.0);
        for (xp, vigor) in [(150.0, 1.0), (150.0, 1.0)] {
            play.press_button("shop", "raiseVigor");
            assert_eq!(play.slot("pickups.skills.xp"), xp, "{language:?}");
            assert_eq!(play.slot("pickups.skills.vigor"), vigor, "{language:?}");
        }
        assert_eq!(play.sounds(), ["weapons/dry_fire"], "{language:?}");
        set_health(&play.level, 200.0);
        play.level.run(2);
        assert_eq!(play.health(), 105.0, "{language:?}");

        play.press_button("shop", "close");
        assert_eq!(play.menu(), None, "{language:?}");
        // The same button a step away from the counter.
        play.go(AWAY);
        play.press_button("shop", "sellShells");
        assert_eq!(play.counts(both), [455, 24], "{language:?}");
    }
}

#[test]
fn the_machine_vends_and_the_vault_opens_once_for_its_price() {
    for language in BOTH {
        let mut play = start(language);
        play.hold("cash", 60);
        let both = ["cash", "shells"];
        play.go(MACHINE);
        assert_eq!(play.counts(both), [10, 24], "{language:?}");
        assert!(play.sounds().is_empty(), "{language:?}");
        play.come_back_to(MACHINE);
        assert_eq!(play.counts(both), [10, 24], "{language:?}");
        assert_eq!(play.sounds(), ["weapons/dry_fire"], "{language:?}");

        let shut = play.door_height("vault_door");
        play.come_back_to(VAULT_PLATE);
        assert_eq!(play.sounds(), ["weapons/dry_fire"], "{language:?}");
        play.hold("cash", 1200);
        play.come_back_to(VAULT_PLATE);
        assert_eq!(play.counts(["cash"]), [700], "{language:?}");
        assert_eq!(play.slot("pickups.vault.open"), 1.0, "{language:?}");
        play.level.run(90);
        assert!(play.door_height("vault_door") > shut + 1.0, "{language:?}");
        // The plate is quiet from then on.
        play.come_back_to(VAULT_PLATE);
        assert_eq!(play.counts(["cash"]), [700], "{language:?}");
        assert!(play.sounds().is_empty(), "{language:?}");
    }
}

fn enemies(play: &Play) -> Vec<EntityId> {
    let registry = play.level.ctx.registry.borrow();
    registry
        .query_by_component_and_tag(ComponentKind::Health, Some("enemy"))
        .map(|(id, _)| id)
        .collect()
}

/// `attacker` deals `victim` more than it can take, armour and all.
fn kill(play: &Play, victim: EntityId, attacker: Option<EntityId>) {
    let mut from = DamageContext::new("test", DamageProducer::InTick);
    from.attacker = attacker;
    let blow = DamagePayload {
        amount: 1000.0,
        impulse: Vec3::ZERO,
        damage_type: None,
    };
    let mut registry = play.level.ctx.registry.borrow_mut();
    apply_damage_with_context(&mut registry, victim, &blow, from);
}

#[test]
fn enough_shots_or_kills_bring_the_arenas_medkit_back() {
    for language in BOTH {
        let mut play = start_with(language, Enemies::Prey);
        let take = |play: &mut Play| {
            set_health(&play.level, 50.0);
            play.go(ARENA_MEDKIT);
            play.go(AWAY);
            assert!(!play.lies_at("arena_health"), "{language:?}");
        };
        let medkit = point(&play.level, "arena_health");

        take(&mut play);
        play.set_slot("pickups.hunt.shots", 198.0);
        play.shoot();
        play.level.run(20);
        assert_eq!(play.slot("pickups.hunt.shots"), 199.0, "{language:?}");
        assert!(!play.lies_at("arena_health"), "{language:?}");
        play.shoot();
        assert!(
            frames_until_back(&mut play.level, medkit, 5).is_some(),
            "{language:?}"
        );
        assert_eq!(play.slot("pickups.hunt.shots"), 0.0, "{language:?}");

        take(&mut play);
        let prey = enemies(&play);
        let player = Some(play.level.pawn);
        assert_eq!(prey.len(), 2, "{language:?}");
        kill(&play, prey[0], player);
        play.level.run(2);
        assert_eq!(play.slot("pickups.hunt.kills"), 1.0, "{language:?}");
        assert!(!play.lies_at("arena_health"), "{language:?}");
        play.set_slot("pickups.hunt.kills", 19.0);
        kill(&play, prey[1], player);
        assert!(
            frames_until_back(&mut play.level, medkit, 5).is_some(),
            "{language:?}"
        );
        assert_eq!(play.slot("pickups.hunt.kills"), 0.0, "{language:?}");
    }
}

#[test]
fn dying_opens_a_screen_whose_button_brings_the_player_back_and_closes_it() {
    for language in BOTH {
        let mut play = start(language);
        set_health(&play.level, 40.0);
        play.press_button("death", "respawn");
        play.level.run(5);
        assert_eq!(play.health(), 40.0, "{language:?}: living");
        assert_eq!(play.menu(), None, "{language:?}: nobody died");

        for death in 1..=2 {
            kill(&play, play.level.pawn, None);
            play.level.run(5);
            play.level.app.dispatch_system_commands();
            assert_eq!(play.health(), 0.0, "{language:?}: death {death}");
            let menu = play.menu();
            assert_eq!(
                menu.as_deref(),
                Some("death"),
                "{language:?}: death {death}"
            );

            play.press_button("death", "respawn");
            assert_eq!(play.menu(), None, "{language:?}: death {death}");
            play.level.run(5);
            play.level.app.dispatch_system_commands();
            assert_eq!(play.health(), 100.0, "{language:?}: death {death}");
            assert_eq!(play.menu(), None, "{language:?}: death {death}");
        }
    }
}
