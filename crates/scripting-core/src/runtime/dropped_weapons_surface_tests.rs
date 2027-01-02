//! What becomes of a dropped weapon, authored through the shipped SDK in both
//! languages.
//! See: context/lib/items.md §3 · context/lib/scripting.md §7

use postretro_entities::ScriptCtx;
use postretro_entities::data_descriptors::WhenFull;
use postretro_foundation::{
    DroppedKeep, DroppedOverrides, DroppedRule, DroppedVisibility, DroppedWieldables, NumberOrIr,
};

use super::gives_surface_tests::{WEAPON, bundled, luau, luau_weapon};
use super::mod_root_test_fixtures::{luau_table, player_movement, reload, runtime};

const TS: &str = r#"
import { defineEntity, defineMod, defineStore, read } from "postretro";
const skills = defineStore("skills", {
  straps: { type: "number", default: 0, range: [0, 4], perOwner: true },
});
const hero = defineEntity({
  canonicalName: "hero",
  components: { movement: MOVEMENT, inventory: { whenFull: "trade", slots: read(skills.straps).plus(2) } },
});
const gun = defineEntity({
  canonicalName: "gun",
  components: { weapon: WEAPON, touchable: { dropped: { visibleTo: "everyone", despawnMs: 0 } } },
});
export default defineMod({
  name: "Drops", id: "drops", version: "1", entities: [hero, gun], stores: [skills],
  droppedWieldables: { max: 8, visibleTo: "dropper", despawnMs: 30000, keep: "run" },
});
"#;

const LUAU: &str = r#"
local skills = defineStore("skills", {
  straps = { type = "number", default = 0, range = { 0, 4 }, perOwner = true },
})
local hero = defineEntity({
  canonicalName = "hero",
  components = { movement = MOVEMENT, inventory = { whenFull = "trade", slots = read(skills.straps):plus(2) } },
})
local gun = defineEntity({
  canonicalName = "gun",
  components = { weapon = WEAPON, touchable = { dropped = { visibleTo = "everyone", despawnMs = 0 } } },
})
return defineMod({
  name = "Drops", id = "drops", version = "1", entities = { hero, gun }, stores = { skills },
  droppedWieldables = { max = 8, visibleTo = "dropper", despawnMs = 30000, keep = "run" },
})
"#;

#[test]
fn both_languages_author_the_rules_of_full_hands_and_dropped_weapons() {
    let game = DroppedWieldables {
        max: 8,
        rule: DroppedRule {
            visible_to: DroppedVisibility::Dropper,
            despawn_ms: 30_000.0,
            keep: DroppedKeep::Run,
        },
    };
    let of_gun = DroppedOverrides {
        visible_to: Some(DroppedVisibility::Everyone),
        despawn_ms: Some(0.0),
        keep: None,
    };
    let ts = TS
        .replace("WEAPON", WEAPON)
        .replace("MOVEMENT", &player_movement().to_string());
    let lua = LUAU
        .replace("WEAPON", &luau_weapon())
        .replace("MOVEMENT", &luau_table(&player_movement()));
    for (language, root) in [("ts", bundled(&ts)), ("luau", luau(&lua))] {
        let ctx = ScriptCtx::new();
        let mut runtime = runtime(&ctx);
        runtime
            .run_mod_init(&root.0)
            .unwrap_or_else(|error| panic!("{language} first load: {error}"));
        let manifest = runtime.mod_manifest().unwrap();
        let first = (manifest.dropped_wieldables, manifest.entities.clone());
        reload(&mut runtime, &ctx, &root)
            .unwrap_or_else(|error| panic!("{language} reload: {error}"));
        let registry = ctx.data_registry.borrow();
        let reloaded = (registry.dropped_wieldables, registry.entities.clone());
        for (gate, (rule, entities)) in [("first load", first), ("reload", reloaded)] {
            assert_eq!(rule, game, "{language} {gate}");
            let entity = |name: &str| {
                entities
                    .iter()
                    .find(|entity| entity.canonical_name.as_deref() == Some(name))
                    .unwrap_or_else(|| panic!("{language} {gate}: {name} is declared"))
            };
            let inventory = entity("hero").inventory.as_ref().unwrap();
            assert_eq!(inventory.when_full, WhenFull::Trade, "{language} {gate}");
            let slots = inventory.slots.as_ref().unwrap();
            assert!(matches!(slots, NumberOrIr::Ir(_)), "{language} {gate}");
            let touchable = entity("gun").touchable.as_ref().unwrap();
            assert_eq!(touchable.dropped, Some(of_gun), "{language} {gate}");
        }
    }
}
