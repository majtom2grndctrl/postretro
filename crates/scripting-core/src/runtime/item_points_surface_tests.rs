//! `itemSpawns`, `pickedUp` and `shotFired`, authored through the shipped SDK in
//! both languages.
//! See: context/lib/items.md §3 · context/lib/scripting.md §12 (Player events)

use postretro_entities::ScriptCtx;
use postretro_foundation::ItemSpawns;

use super::gives_surface_tests::{WEAPON, bundled, luau, luau_weapon};
use super::mod_root_test_fixtures::{reload, runtime};
use crate::data_descriptors::PlayerEventTrigger;

const TS: &str = r#"
import { defineEntity, defineMod, defineReaction, fists, pickedUp, players, shotFired } from "postretro";
import type { PlayerEventParams } from "postretro";
const gun = defineEntity({
  canonicalName: "gun", components: { weapon: WEAPON, touchable: {} },
});
const key = defineEntity({ canonicalName: "key", components: { touchable: {} } });
const heard = defineReaction("heard", (on: PlayerEventParams) => on.player.damage(1));
export default defineMod({
  name: "Points", id: "points", version: "1", entities: [gun, key], reactions: [heard],
  itemSpawns: { respawnMs: 30000, perPlayer: true, keepTaken: true },
  playerEvents: [
    players().on(pickedUp(), [heard]),
    players().on(pickedUp(key), [heard]),
    players().on(pickedUp(gun), [heard]),
    players().on(shotFired(), [heard]),
    players().on(shotFired(fists), [heard]),
  ],
});
"#;

const LUAU: &str = r#"
local gun = defineEntity({
  canonicalName = "gun", components = { weapon = WEAPON, touchable = {} },
})
local key = defineEntity({ canonicalName = "key", components = { touchable = {} } })
local heard = defineReaction("heard", function(on) return on.player:damage(1) end)
return defineMod({
  name = "Points", id = "points", version = "1", entities = { gun, key }, reactions = { heard },
  itemSpawns = { respawnMs = 30000, perPlayer = true, keepTaken = true },
  playerEvents = {
    players():on(pickedUp(), { heard }),
    players():on(pickedUp(key), { heard }),
    players():on(pickedUp(gun), { heard }),
    players():on(shotFired(), { heard }),
    players():on(shotFired(fists), { heard }),
  },
})
"#;

#[test]
fn both_languages_author_the_item_point_rule_and_the_events_of_takes_and_shots() {
    let game = ItemSpawns {
        respawn_ms: 30_000.0,
        per_player: true,
        keep_taken: true,
    };
    let picked_up = |item: Option<&str>| PlayerEventTrigger::PickedUp {
        item: item.map(str::to_string),
    };
    let shot_fired = |weapon: Option<&str>| PlayerEventTrigger::ShotFired {
        weapon: weapon.map(str::to_string),
    };
    let triggers = [
        picked_up(None),
        picked_up(Some("key")),
        picked_up(Some("gun")),
        shot_fired(None),
        shot_fired(Some("fists")),
    ];
    for (language, root) in [
        ("ts", bundled(&TS.replace("WEAPON", WEAPON))),
        ("luau", luau(&LUAU.replace("WEAPON", &luau_weapon()))),
    ] {
        let ctx = ScriptCtx::new();
        let mut runtime = runtime(&ctx);
        runtime
            .run_mod_init(&root.0)
            .unwrap_or_else(|error| panic!("{language} first load: {error}"));
        let manifest = runtime.mod_manifest().unwrap();
        let first = (manifest.item_spawns, manifest.player_events.clone());
        reload(&mut runtime, &ctx, &root)
            .unwrap_or_else(|error| panic!("{language} reload: {error}"));
        let registry = ctx.data_registry.borrow();
        let reloaded = (registry.item_spawns, registry.global_player_events.clone());
        for (gate, (rule, events)) in [("first load", first), ("reload", reloaded)] {
            assert_eq!(rule, game, "{language} {gate}");
            let heard: Vec<_> = events.iter().map(|event| event.trigger.clone()).collect();
            assert_eq!(heard, triggers, "{language} {gate}");
        }
    }
}

#[test]
fn both_languages_refuse_what_is_no_item_or_no_weapon_where_it_is_named() {
    for (call, names) in [
        ("pickedUp(\"medkit\")", "pickedUp"),
        ("pickedUp(prop)", "pickedUp"),
        ("shotFired(\"gun\")", "shotFired"),
        ("shotFired(key)", "shotFired"),
    ] {
        let ts = format!(
            r#"import {{ defineEntity, pickedUp, shotFired }} from "postretro";
            const key = defineEntity({{ canonicalName: "key", components: {{ touchable: {{}} }} }});
            const prop = defineEntity({{ canonicalName: "prop", components: {{ health: {{ max: 1 }} }} }});
            export default {call};"#
        );
        let lua = format!(
            r#"local key = defineEntity({{ canonicalName = "key", components = {{ touchable = {{}} }} }})
            local prop = defineEntity({{ canonicalName = "prop", components = {{ health = {{ max = 1 }} }} }})
            return {call}"#
        );
        for (language, root) in [("ts", bundled(&ts)), ("luau", luau(&lua))] {
            let error = runtime(&ScriptCtx::new())
                .run_mod_init(&root.0)
                .expect_err("no such handle")
                .to_string();
            assert!(
                error.contains(&format!("{names}: pass the")),
                "{language} {call}: {error}"
            );
        }
    }
}
