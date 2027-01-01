// Entity addressing SDK surface in both runtimes: group opacity, the verbs
// each target carries, and the wire each lowers to.
// See: context/lib/scripting.md §12 (Entity addressing)
use super::*;

/// Run a Luau chunk whose body is expected to raise; return the error text.
fn luau_error(body: &str) -> String {
    let source = format!(
        r#"
        local Postretro = require("postretro")
        local ok, err = pcall(function()
            {body}
        end)
        assert(not ok, "the chunk must raise")
        return tostring(err)
        "#
    );
    let value = luau_fixture_value(&source);
    value.as_str().expect("error text").to_string()
}

// A group is opaque. `#group`, `group[1]`, `group.length`,
// `for _ in group`, a verb its kind lacks, and a verb called with `.` instead
// of `:` each raise naming the call that built the group; none reads as 0 or
// nil, and none builds a command from shifted arguments.
#[test]
fn luau_groups_raise_naming_the_call_on_length_index_and_missing_verbs() {
    for (body, call, what) in [
        (
            "return #Postretro.npcs({ tag = \"boss\" })",
            "npcs({ tag = \"boss\" })",
            "has no length",
        ),
        ("return Postretro.npcs()[1]", "npcs()", "cannot be indexed"),
        ("return Postretro.players().length", "players()", "`length`"),
        ("return Postretro.npcs():fire()", "npcs()", "`fire`"),
        (
            "return Postretro.players():update({ aggro = true })",
            "players()",
            "`update`",
        ),
        (
            "return npcs({ tag = \"closet\" }).members",
            "npcs({ tag = \"closet\" })",
            "`members`",
        ),
        (
            "for _ in Postretro.npcs({ tag = \"closet\" }) do end",
            "npcs({ tag = \"closet\" })",
            "cannot be iterated",
        ),
        (
            "local closet = Postretro.npcs({ tag = \"closet\" })\n            return closet.damage(5)",
            "npcs({ tag = \"closet\" }).damage",
            "called with `.`",
        ),
        (
            "local shells = Postretro.defineResource(\"shellsBuck\")\n            return Postretro.players().grantResource(shells, 8)",
            "players().grantResource",
            "called with `.`",
        ),
    ] {
        let error = luau_error(body);
        assert!(
            error.contains(call) && error.contains(what),
            "`{body}` must raise naming `{call}` ({what}): {error}"
        );
    }

    // Luau's `pairs` ignores metatables, so it cannot raise on a group; it
    // walks the empty target table and yields no member.
    let members = luau_fixture_value(
        r#"
        local Postretro = require("postretro")
        local count = 0
        for _ in pairs(Postretro.npcs({ tag = "closet" })) do
          count += 1
        end
        return count
        "#,
    );
    assert_eq!(
        members.as_f64(),
        Some(0.0),
        "`pairs(group)` yields no member"
    );
}

// The retired free verbs and group constructors are gone, so a
// call raises instead of emitting a tag-keyed descriptor.
#[test]
fn luau_retired_free_verbs_and_world_are_absent() {
    let value = luau_fixture_value(
        r#"
        local Postretro = require("postretro")
        -- Strict globals raise on an undeclared read; probe the SDK globals.
        local function absent(name) return rawget(_G, name) == nil end
        return {
          moduleDamage = Postretro.damage == nil,
          globalDamage = absent("damage"),
          enemies = absent("enemies") and Postretro.enemies == nil,
          spawner = absent("spawner") and Postretro.spawner == nil,
          armTrigger = absent("armTrigger") and absent("disarmTrigger"),
          grants = absent("grantHealth") and absent("grantAmmo") and absent("grantResource") and absent("takeResource") and absent("addSlot"),
          onTriggerEvent = absent("onTriggerEvent"),
          world = absent("world") and Postretro.world == nil,
        }
        "#,
    );
    for (name, absent) in value.as_object().expect("table") {
        assert_eq!(absent, &serde_json::json!(true), "`{name}` must be retired");
    }
}

// An unknown map kind raises naming the call in both
// runtimes before any engine query runs.
#[test]
fn get_map_entities_rejects_an_unknown_kind_naming_the_call_in_both_runtimes() {
    for kind in ["npc", "transform"] {
        let ts = quickjs_fixture_value(&format!(
            r#"
            import {{ getMapEntities }} from "postretro";
            let message = "no-throw";
            try {{ getMapEntities("{kind}" as never); }} catch (e) {{ message = String(e); }}
            JSON.stringify(message);
            "#
        ));
        let luau = luau_error(&format!("return Postretro.getMapEntities(\"{kind}\")"));
        for (runtime, error) in [("ts", ts.as_str().unwrap().to_string()), ("luau", luau)] {
            assert!(
                error.contains("getMapEntities") && error.contains(kind),
                "{runtime}: `getMapEntities(\"{kind}\")` must raise naming the call: {error}"
            );
        }
    }
}

// SDK half: `players()` emits kind-bearing group commands
// for every player; `on.activators` and `on.trigger` lower to one
// `{ primitive, target, args }` descriptor for only that fire's subjects. TS
// and Luau agree byte for byte, Luau through colon calls.
#[test]
fn group_and_subject_token_commands_lower_to_their_wire_in_both_runtimes() {
    let ts = quickjs_fixture_value(
        r#"
        import { defineReaction, defineResource, players, type TriggerEventParams } from "postretro";
        const shellsBuck = defineResource("shellsBuck");
        const everyPlayer = defineReaction("everyPlayer", players().grantHealth(25));
        const thisFire = defineReaction("thisFire", (on: TriggerEventParams) => on.activators.grantHealth(25));
        const hurt = defineReaction("hurt", (on: TriggerEventParams) => on.activators.damage(5));
        const ammo = defineReaction("ammo", (on: TriggerEventParams) => on.activators.grantResource(shellsBuck, 8));
        const disarm = defineReaction("disarm", (on: TriggerEventParams) => on.trigger.disarm());
        const rearm = defineReaction("rearm", (on: TriggerEventParams) => on.trigger.arm());
        JSON.stringify([everyPlayer, thisFire, hurt, ammo, disarm, rearm]);
        "#,
    );
    let luau = luau_fixture_value(
        r#"
        local Postretro = require("postretro")
        local shellsBuck = Postretro.defineResource("shellsBuck")
        return {
          Postretro.defineReaction("everyPlayer", Postretro.players():grantHealth(25)),
          Postretro.defineReaction("thisFire", function(on) return on.activators:grantHealth(25) end),
          Postretro.defineReaction("hurt", function(on) return on.activators:damage(5) end),
          Postretro.defineReaction("ammo", function(on) return on.activators:grantResource(shellsBuck, 8) end),
          Postretro.defineReaction("disarm", function(on) return on.trigger:disarm() end),
          Postretro.defineReaction("rearm", function(on) return on.trigger:arm() end),
        }
        "#,
    );
    assert_eq!(
        serde_json::to_vec(&ts).unwrap(),
        serde_json::to_vec(&luau).unwrap(),
        "TS and Luau addressing wire diverged"
    );
    assert_eq!(
        ts,
        serde_json::json!([
            { "name": "everyPlayer", "primitive": "grantHealth", "kind": "player", "args": { "amount": 25 } },
            { "name": "thisFire", "primitive": "grantHealth", "target": "@activators", "args": { "amount": 25 } },
            { "name": "hurt", "primitive": "applyDamage", "target": "@activators", "args": { "amount": 5 } },
            { "name": "ammo", "primitive": "grantResource", "target": "@activators", "args": { "resource": { "kind": "resource", "name": "shellsBuck" }, "amount": 8 } },
            { "name": "disarm", "primitive": "disarmTrigger", "target": "@trigger", "args": {} },
            { "name": "rearm", "primitive": "armTrigger", "target": "@trigger", "args": {} },
        ])
    );
}

// A group command is one descriptor legal both as a reaction body and,
// unspread, as a sequence entry. Wire half: no SDK builder emits an entry
// carrying both `id` and `kind`.
#[test]
fn group_commands_are_sequence_entries_and_never_carry_an_id() {
    let ts = quickjs_fixture_value(
        r#"
        import { defineReaction, defineResource, npcs, players, wait } from "postretro";
        const shellsBuck = defineResource("shellsBuck");
        const closet = npcs({ tag: "closet" });
        JSON.stringify(defineReaction("reveal", {
          sequence: [...wait(800, { interruptible: true }), closet.update({ aggro: true }), closet.damage(5), players().grantResource(shellsBuck, 8)],
        }));
        "#,
    );
    let luau = luau_fixture_value(
        r#"
        local Postretro = require("postretro")
        local shellsBuck = Postretro.defineResource("shellsBuck")
        local closet = Postretro.npcs({ tag = "closet" })
        local steps = Postretro.wait(800, { interruptible = true })
        table.insert(steps, closet:update({ aggro = true }))
        table.insert(steps, closet:damage(5))
        table.insert(steps, Postretro.players():grantResource(shellsBuck, 8))
        return Postretro.defineReaction("reveal", { sequence = steps })
        "#,
    );
    assert_eq!(ts, luau, "TS and Luau group sequences diverged");
    let steps = ts["sequence"].as_array().expect("sequence");
    assert_eq!(steps.len(), 4);
    for step in &steps[1..] {
        assert!(
            step.get("kind").is_some(),
            "group step carries `kind`: {step}"
        );
        assert!(
            step.get("id").is_none(),
            "a group step never carries `id`: {step}"
        );
        assert!(
            step.get("target").is_none(),
            "a group step never carries `target`: {step}"
        );
    }
    assert_eq!(steps[1]["tag"], "closet");
    assert!(steps[3].get("tag").is_none(), "`players()` takes no tag");
}

// A subject-token command is one descriptor legal both as a reaction body and,
// unspread, as a sequence entry before any `wait` — the same dual use a group
// command has. The SDK wire parses to the token arms (`@activators`,
// `@trigger`) in both runtimes, so a pre-`wait` token step is authorable.
#[test]
fn subject_token_commands_are_sequence_entries_in_both_runtimes() {
    use crate::data_descriptors::{
        GroupKind, GroupTarget, LevelManifest, ReactionDescriptor, SequenceTarget,
    };
    let ts = quickjs_fixture_value(
        r#"
        import { defineReaction, defineResource, players, wait, type TriggerEventParams } from "postretro";
        const shellsBuck = defineResource("shellsBuck");
        JSON.stringify(defineReaction("ambush", (on: TriggerEventParams) => ({
          sequence: [
            on.activators.grantHealth(25),
            on.trigger.disarm(),
            players().damage(5),
            ...wait(800),
            players().grantResource(shellsBuck, 8),
          ],
        })));
        "#,
    );
    let luau = luau_fixture_value(
        r#"
        local Postretro = require("postretro")
        local shellsBuck = Postretro.defineResource("shellsBuck")
        return Postretro.defineReaction("ambush", function(on)
          local steps = {
            on.activators:grantHealth(25),
            on.trigger:disarm(),
            Postretro.players():damage(5),
          }
          for _, step in Postretro.wait(800) do
            table.insert(steps, step)
          end
          table.insert(steps, Postretro.players():grantResource(shellsBuck, 8))
          return { sequence = steps }
        end)
        "#,
    );
    assert_eq!(
        serde_json::to_vec(&ts).unwrap(),
        serde_json::to_vec(&luau).unwrap(),
        "TS and Luau token sequences diverged"
    );
    assert_eq!(
        ts["sequence"][0],
        serde_json::json!({ "primitive": "grantHealth", "target": "@activators", "args": { "amount": 25 } })
    );
    assert_eq!(
        ts["sequence"][1],
        serde_json::json!({ "primitive": "disarmTrigger", "target": "@trigger", "args": {} })
    );

    // The emitted wire is exactly what the manifest parser takes.
    let runtime = rquickjs::Runtime::new().unwrap();
    let context = rquickjs::Context::full(&runtime).unwrap();
    let manifest = context.with(|ctx| {
        let value: rquickjs::Value = ctx
            .eval(format!("({{ reactions: [{ts}] }})"))
            .expect("manifest literal evaluates");
        LevelManifest::from_js_value(&ctx, value).expect("manifest parses")
    });
    let [ambush] = manifest.reactions.as_slice() else {
        panic!("the token sequence installs: {manifest:?}");
    };
    let ReactionDescriptor::Sequence(steps) = &ambush.descriptor else {
        panic!("expected a sequence");
    };
    let player = SequenceTarget::Group(GroupTarget {
        kind: GroupKind::Player,
        tag: None,
    });
    assert_eq!(
        steps.iter().map(|step| step.id.clone()).collect::<Vec<_>>(),
        vec![
            SequenceTarget::Activators,
            SequenceTarget::FiredTrigger,
            player.clone(),
            SequenceTarget::Wait,
            player,
        ]
    );
}

// `defineTriggerEvent` lowers reaction handles to names and keeps the
// tag-keyed mod-global wire, `levels` included, in both runtimes.
#[test]
fn define_trigger_event_builds_the_tag_keyed_wire_in_both_runtimes() {
    let ts = quickjs_fixture_value(
        r#"
        import { defineReaction, defineTriggerEvent } from "postretro";
        const beat = defineReaction("story.beat", { primitive: "playSound", args: { sound: "beat" } });
        JSON.stringify([
          defineTriggerEvent({ tag: "story", event: "enter", fire: [beat, "story.choice"] }),
          defineTriggerEvent({ tag: "story", event: "exit", fire: [beat], levels: ["campaign"] }),
        ]);
        "#,
    );
    let luau = luau_fixture_value(
        r#"
        local beat = defineReaction("story.beat", { primitive = "playSound", args = { sound = "beat" } })
        return {
          defineTriggerEvent({ tag = "story", event = "enter", fire = { beat, "story.choice" } }),
          defineTriggerEvent({ tag = "story", event = "exit", fire = { beat }, levels = { "campaign" } }),
        }
        "#,
    );
    assert_eq!(ts, luau, "TS and Luau mod-global trigger events diverged");
    assert_eq!(
        ts,
        serde_json::json!([
            { "tag": "story", "event": "enter", "fire": ["story.beat", "story.choice"] },
            { "tag": "story", "event": "exit", "fire": ["story.beat"], "levels": ["campaign"] },
        ])
    );
}

#[test]
fn teleport_subject_commands_emit_identical_wire_in_both_runtimes() {
    let ts = quickjs_fixture_value(
        r#"
        import { defineReaction, type TeleportEventParams } from "postretro";
        JSON.stringify([
          defineReaction("used", (on: TeleportEventParams) => on.teleporter.disarm()),
          defineReaction("rearm", (on: TeleportEventParams) => on.teleporter.arm()),
          defineReaction("heal", (on: TeleportEventParams) => on.activators.grantHealth(5)),
        ]);
    "#,
    );
    let lua = luau_fixture_value(
        r#"
        return {
          defineReaction("used", function(on) return on.teleporter:disarm() end),
          defineReaction("rearm", function(on) return on.teleporter:arm() end),
          defineReaction("heal", function(on) return on.activators:grantHealth(5) end),
        }
    "#,
    );
    assert_eq!(
        serde_json::to_vec(&ts).unwrap(),
        serde_json::to_vec(&lua).unwrap()
    );
    assert_eq!(ts[0]["target"], "@teleporter");
    assert_eq!(ts[1]["primitive"], "armTeleporter");
    assert_eq!(ts[2]["target"], "@activators");
}

#[test]
fn seam_subject_commands_emit_identical_wire_in_both_runtimes() {
    let ts = quickjs_fixture_value(
        r#"
        import { defineReaction, type SeamEventParams } from "postretro";
        JSON.stringify([
          defineReaction("sealed", (on: SeamEventParams) => on.seam.disarm()),
          defineReaction("open", (on: SeamEventParams) => on.seam.arm()),
          defineReaction("heal", (on: SeamEventParams) => on.activators.grantHealth(5)),
        ]);
    "#,
    );
    let lua = luau_fixture_value(
        r#"
        return {
          defineReaction("sealed", function(on) return on.seam:disarm() end),
          defineReaction("open", function(on) return on.seam:arm() end),
          defineReaction("heal", function(on) return on.activators:grantHealth(5) end),
        }
    "#,
    );
    assert_eq!(
        serde_json::to_vec(&ts).unwrap(),
        serde_json::to_vec(&lua).unwrap()
    );
    assert_eq!(ts[0]["target"], "@seam");
    assert_eq!(ts[0]["primitive"], "disarmSeam");
    assert_eq!(ts[1]["primitive"], "armSeam");
    assert_eq!(ts[2]["target"], "@activators");
}

#[test]
fn life_state_verbs_and_predicates_lower_identically_in_both_sdks() {
    let ts = quickjs_fixture_value(
        r#"
        import { defineReaction, inLifeState, becomes, players, type PlayerEventParams,
          type TriggerEventParams } from "postretro";
        const down = defineReaction("down", (on: PlayerEventParams) => on.player.setLifeState("down"));
        const respawn = defineReaction("respawn", players().respawn());
        const revive = defineReaction("revive", (on: TriggerEventParams) =>
          on.activators.respawn({ health: 25, lifeState: "alive" }));
        const allDown = defineReaction("allDown", players().setLifeState("down"));
        const selectedRespawn = defineReaction("selectedRespawn", (on: PlayerEventParams) => on.player.respawn({ lifeState: "alive" }));
        const touchDown = defineReaction("touchDown", (on: TriggerEventParams) => on.activators.setLifeState("down"));
        JSON.stringify({ reactions: [down, respawn, revive, allDown, selectedRespawn, touchDown],
          event: players().on(becomes(inLifeState("down")), [respawn]) });
        "#,
    );
    let luau = luau_fixture_value(
        r#"
        local P = require("postretro")
        local down = P.defineReaction("down", function(on) return on.player:setLifeState("down") end)
        local respawn = P.defineReaction("respawn", P.players():respawn())
        local revive = P.defineReaction("revive", function(on)
          return on.activators:respawn({ health = 25, lifeState = "alive" }) end)
        local allDown = P.defineReaction("allDown", P.players():setLifeState("down"))
        local selectedRespawn = P.defineReaction("selectedRespawn", function(on) return on.player:respawn({ lifeState = "alive" }) end)
        local touchDown = P.defineReaction("touchDown", function(on) return on.activators:setLifeState("down") end)
        return { reactions = { down, respawn, revive, allDown, selectedRespawn, touchDown },
          event = P.players():on(P.becomes(P.inLifeState("down")), { respawn }) }
        "#,
    );
    assert_eq!(ts, luau, "life-state SDK wire diverged");
    assert_eq!(
        ts["reactions"][0]["args"],
        serde_json::json!({ "state": "down" })
    );
    assert_eq!(ts["reactions"][1]["args"], serde_json::json!({}));
    assert_eq!(
        ts["reactions"][2]["args"],
        serde_json::json!({ "health": 25, "state": "alive" })
    );
    assert_eq!(
        ts["event"]["condition"],
        serde_json::json!({ "op": "input", "name": "player.inLifeState:down" })
    );
}
