//! Wire parity for NPC impact life-state effects and entry subscriptions.
//! See: context/lib/scripting.md §12 (NPC life states).

use super::*;

// Regression: public `afterMs` must lower to the raw `after_ms` contract.
#[test]
fn npc_life_state_builders_lower_identically_across_runtimes() {
    const TYPESCRIPT: &str = r#"
        import { defineImpactEvent, defineMod, defineReaction, entersLifeState, npcs } from "postretro";
        const enter = defineReaction("waves.enter", npcs({ tag: "wave" }).update({ aggro: true }));
        const policy = defineImpactEvent("revive", { tag: "wave" }, ({ target }) => [
          { when: target.inLifeState("down"), do: [
            target.setLifeState("dead"),
            target.setLifeState("alive", { afterMs: 0 }),
            target.setLifeState("alive", { afterMs: 3000 }),
          ] },
        ]);
        const mod = defineMod({ name: "Waves", id: "waves", version: "1",
          defaultNpcLifeStates: { initial: "alive", states: { alive: {}, dead: { body: "corpse" } } },
          corpses: { budget: 1 },
          npcEvents: [npcs({ tag: "wave" }).on(entersLifeState("dead"), [enter, "cue"]),
            npcs().on(entersLifeState("alive"), [])],
        });
        JSON.stringify({
          policy: (policy as unknown as { policy: unknown[] }).policy,
          npcEvents: mod.npcEvents,
          defaultNpcLifeStates: mod.defaultNpcLifeStates,
          corpses: mod.corpses,
        });
    "#;
    const LUAU: &str = r#"
        local Postretro = require("postretro")
        local enter = Postretro.defineReaction("waves.enter", Postretro.npcs({ tag = "wave" }):update({ aggro = true }))
        local policy = Postretro.defineImpactEvent("revive", { tag = "wave" }, function(impact)
          local target = impact.target
          return {{ when = target:inLifeState("down"), ["do"] = {
            target:setLifeState("dead"),
            target:setLifeState("alive", { afterMs = 0 }),
            target:setLifeState("alive", { afterMs = 3000 }),
          } }}
        end)
        local mod = Postretro.defineMod({ name = "Waves", id = "waves", version = "1",
          defaultNpcLifeStates = { initial = "alive", states = { alive = {}, dead = { body = "corpse" } } },
          corpses = { budget = 1 },
          npcEvents = {Postretro.npcs({ tag = "wave" }):on(Postretro.entersLifeState("dead"), {enter, "cue"}),
            npcs():on(entersLifeState("alive"), {})},
        })
        return { policy = policy.policy, npcEvents = mod.npcEvents,
          defaultNpcLifeStates = mod.defaultNpcLifeStates, corpses = mod.corpses }
    "#;
    let ts = quickjs_fixture_value(TYPESCRIPT);
    assert_eq!(ts, luau_fixture_value(LUAU));
    assert_eq!(
        ts,
        serde_json::json!({
            "policy": [{
                "when": { "op": "input", "name": "@impact.target.inLifeState:down" },
                "do": [
                    { "primitive": "setLifeState", "target": "@impact.target", "args": { "state": "dead" } },
                    { "primitive": "setLifeState", "target": "@impact.target", "args": { "state": "alive", "after_ms": 0 } },
                    { "primitive": "setLifeState", "target": "@impact.target", "args": { "state": "alive", "after_ms": 3000 } },
                ],
            }],
            "npcEvents": [
                { "tag": "wave", "source": {"kind": "entersLifeState", "state": "dead" }, "fire": ["waves.enter", "cue"] },
                { "source": {"kind": "entersLifeState", "state": "alive" }, "fire": [] },
            ],
            "defaultNpcLifeStates": { "initial": "alive", "states": { "alive": {}, "dead": { "body": "corpse" } } },
            "corpses": { "budget": 1 },
        })
    );
}
