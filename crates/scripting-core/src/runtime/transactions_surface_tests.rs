//! `defineTransaction`, `transact`, `transacted` and `refused`, authored through
//! the shipped SDK in both languages.
//! See: context/lib/items.md §4

use postretro_entities::ScriptCtx;
use postretro_foundation::Credits;

use super::gives_surface_tests::{WEAPON, bundled, luau, luau_weapon};
use super::mod_root_test_fixtures::{reload, runtime};
use crate::data_descriptors::{PlayerEventTrigger, ReactionDescriptor};

const TS: &str = r#"
import {
  defineEntity, defineMod, defineReaction, defineResource, defineStore, defineTransaction, getGameState, players,
  read, refused, transacted,
} from "postretro";
import type { PlayerEventParams } from "postretro";
const { player } = getGameState();
const cash = defineResource("cash", { max: 999 });
const skills = defineStore("skills", {
  vigor: { type: "number", default: 0, range: [0, 5], perOwner: true, network: "ownerPrivate" },
});
const gun = defineEntity({ canonicalName: "gun", components: { weapon: WEAPON, touchable: {} } });
const raiseVigor = defineTransaction({
  cost: [cash.amount(read(skills.vigor).plus(1).times(100))],
  gives: [skills.vigor.amount(1), gun],
  when: read(player.health).ge(1),
  credits: "everyone",
});
const gift = defineTransaction({ gives: [cash.amount(5)], when: true });
const buy = defineReaction("buy", (on: PlayerEventParams) => on.player.transact(raiseVigor));
export default defineMod({
  name: "Shop", id: "shop", version: "1", resources: [cash], stores: [skills], entities: [gun],
  transactions: [raiseVigor, gift], reactions: [buy],
  playerEvents: [
    players().on(transacted(), [buy]),
    players().on(transacted(gift), [buy]),
    players().on(refused(), [buy]),
    players().on(refused(gift), [buy]),
    players().on(refused(gun), [buy]),
  ],
});
"#;

const LUAU: &str = r#"
local player = getGameState().player
local cash = defineResource("cash", { max = 999 })
local skills = defineStore("skills", {
  vigor = { type = "number", default = 0, range = { 0, 5 }, perOwner = true, network = "ownerPrivate" },
})
local gun = defineEntity({ canonicalName = "gun", components = { weapon = WEAPON, touchable = {} } })
local raiseVigor = defineTransaction("raiseVigor", {
  cost = { cash:amount(read(skills.vigor):plus(1):times(100)) },
  gives = { skills.vigor:amount(1), gun },
  when = read(player.health):ge(1),
  credits = "everyone",
})
local gift = defineTransaction("gift", { gives = { cash:amount(5) }, when = true })
local buy = defineReaction("buy", function(on) return on.player:transact(raiseVigor) end)
return defineMod({
  name = "Shop", id = "shop", version = "1", resources = { cash }, stores = { skills }, entities = { gun },
  transactions = { raiseVigor, gift }, reactions = { buy },
  playerEvents = {
    players():on(transacted(), { buy }),
    players():on(transacted(gift), { buy }),
    players():on(refused(), { buy }),
    players():on(refused(gift), { buy }),
    players():on(refused(gun), { buy }),
  },
})
"#;

#[test]
fn both_languages_author_the_same_sales_and_the_events_that_hear_them() {
    let mut lowered = Vec::new();
    for (language, root) in [
        ("ts", bundled(&TS.replace("WEAPON", WEAPON))),
        ("luau", luau(&LUAU.replace("WEAPON", &luau_weapon()))),
    ] {
        let ctx = ScriptCtx::new();
        let mut runtime = runtime(&ctx);
        runtime
            .run_mod_init(&root.0)
            .unwrap_or_else(|error| panic!("{language} first load: {error}"));
        let first = runtime.mod_manifest().unwrap().transactions.clone();
        reload(&mut runtime, &ctx, &root)
            .unwrap_or_else(|error| panic!("{language} reload: {error}"));
        let manifest = runtime.mod_manifest().unwrap();
        assert_eq!(
            manifest.transactions, first,
            "{language}: a reload keeps it"
        );

        let [raise, gift] = first.transactions.as_slice() else {
            panic!("{language}: {first:?}");
        };
        assert_eq!(
            (raise.name.as_str(), gift.name.as_str()),
            ("raiseVigor", "gift")
        );
        assert_eq!((raise.cost.len(), raise.gives.len()), (1, 2), "{language}");
        assert_eq!(raise.credits, Credits::Everyone);
        assert!(raise.when.is_some() && gift.cost.is_empty());

        let ReactionDescriptor::Primitive(buy) = &manifest.reactions[0].reaction.descriptor else {
            panic!("{language}: {:?}", manifest.reactions);
        };
        assert_eq!(buy.primitive, "transact");
        let named = serde_json::json!({ "kind": "transaction", "name": "raiseVigor" });
        assert_eq!(buy.args["transaction"], named, "{language}");

        let triggers: Vec<_> = manifest
            .player_events
            .iter()
            .map(|event| event.trigger.clone())
            .collect();
        let gift = || Some("gift".to_string());
        let refused = |transaction, item| PlayerEventTrigger::Refused { transaction, item };
        assert_eq!(
            triggers,
            [
                PlayerEventTrigger::Transacted { transaction: None },
                PlayerEventTrigger::Transacted {
                    transaction: gift()
                },
                refused(None, None),
                refused(gift(), None),
                refused(None, Some("gun".to_string())),
            ],
            "{language}"
        );
        lowered.push(first);
    }
    assert_eq!(lowered[0], lowered[1]);
}

#[test]
fn both_languages_refuse_a_string_where_a_sale_or_an_item_is_named() {
    for (call, names) in [
        ("transacted(\"gift\")", "transacted"),
        ("refused(\"gift\")", "refused"),
    ] {
        let ts =
            format!("import {{ refused, transacted }} from \"postretro\";\nexport default {call};");
        for (language, root) in [
            ("ts", bundled(&ts)),
            ("luau", luau(&format!("return {call}"))),
        ] {
            let error = runtime(&ScriptCtx::new())
                .run_mod_init(&root.0)
                .expect_err("no such handle")
                .to_string();
            assert!(
                error.contains(&format!("{names}: pass")),
                "{language}: {error}"
            );
        }
    }
}
