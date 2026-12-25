// The private mark an unnamed reaction carries to the engine, in both runtimes.
// See: context/lib/scripting.md §2 (Reaction composition)
use super::*;
use serde_json::{Value, json};

/// Each runtime's result, with the name it derives from `playSound("ding")`.
/// The two differ, and each is pinned: a mark that entered the hashed body
/// would move it.
fn in_both_runtimes(ts: &str, luau: &str) -> [(&'static str, &'static str, Value); 2] {
    [
        ("ts", "reaction_fc67325f", quickjs_fixture_value(ts)),
        ("luau", "reaction_ae2d3966", luau_fixture_value(luau)),
    ]
}

#[test]
fn unnamed_reactions_carry_their_derived_name_as_a_mark_and_named_ones_carry_none() {
    let results = in_both_runtimes(
        r#"
        import { defineReaction } from "postretro";
        const body = { primitive: "playSound", args: { sound: "ding" } } as any;
        JSON.stringify([defineReaction(body), defineReaction(() => body), defineReaction("ding", body)]);
        "#,
        r#"
        local Postretro = require("postretro")
        local body = { primitive = "playSound", args = { sound = "ding" } }
        return {
          Postretro.defineReaction(body),
          Postretro.defineReaction(function() return body end),
          Postretro.defineReaction("ding", body),
        }
        "#,
    );
    for (runtime, derived, reactions) in results {
        let unnamed = json!({
            "name": derived, "derivedName": derived,
            "primitive": "playSound", "args": { "sound": "ding" },
        });
        let named = json!({
            "name": "ding", "primitive": "playSound", "args": { "sound": "ding" },
        });
        assert_eq!(
            reactions,
            json!([unnamed.clone(), unnamed, named]),
            "{runtime}"
        );
    }
}

// The last body has no known shape, so each runtime copies its own keys whole:
// the path a mark would leak through.
#[test]
fn a_reaction_built_from_an_unnamed_handle_is_marked_only_when_it_is_unnamed_too() {
    let results = in_both_runtimes(
        r#"
        import { defineReaction } from "postretro";
        const step = { primitive: "playSound", args: { sound: "ding" } } as any;
        const probe = (body: any) => {
          const handle = defineReaction(body) as any;
          const named = defineReaction("ding", handle) as any;
          const again = defineReaction(handle) as any;
          return {
            named: named.name,
            namedMark: named.derivedName ?? "none",
            sameName: again.name === handle.name,
            sameMark: again.derivedName === handle.derivedName,
          };
        };
        JSON.stringify([step, [step], { misspelled: "ding" }].map(probe));
        "#,
        r#"
        local Postretro = require("postretro")
        local step = { primitive = "playSound", args = { sound = "ding" } }
        local function probe(body)
          local handle = Postretro.defineReaction(body)
          local named = Postretro.defineReaction("ding", handle)
          local again = Postretro.defineReaction(handle)
          return {
            named = named.name,
            namedMark = named.derivedName or "none",
            sameName = again.name == handle.name,
            sameMark = again.derivedName == handle.derivedName,
          }
        end
        return { probe(step), probe({ step }), probe({ misspelled = "ding" }) }
        "#,
    );
    let expected = json!({
        "named": "ding", "namedMark": "none", "sameName": true, "sameMark": true,
    });
    for (runtime, _, probes) in results {
        assert_eq!(
            probes,
            json!([expected.clone(), expected.clone(), expected.clone()]),
            "{runtime}"
        );
    }
}

#[test]
fn scope_reactions_keeps_the_mark_of_an_unnamed_reaction_and_adds_none_to_a_named_one() {
    let results = in_both_runtimes(
        r#"
        import { defineReaction, scopeReactions } from "postretro";
        const body = { primitive: "playSound", args: { sound: "ding" } } as any;
        JSON.stringify(scopeReactions(["crypt"], [defineReaction(body), defineReaction("ding", body)]));
        "#,
        r#"
        local Postretro = require("postretro")
        local body = { primitive = "playSound", args = { sound = "ding" } }
        return Postretro.scopeReactions(
          { "crypt" },
          { Postretro.defineReaction(body), Postretro.defineReaction("ding", body) }
        )
        "#,
    );
    for (runtime, derived, scoped) in results {
        assert_eq!(
            scoped,
            json!([
                {
                    "name": derived, "derivedName": derived, "levels": ["crypt"],
                    "primitive": "playSound", "args": { "sound": "ding" },
                },
                {
                    "name": "ding", "levels": ["crypt"],
                    "primitive": "playSound", "args": { "sound": "ding" },
                },
            ]),
            "{runtime}"
        );
    }
}

// Two bodies whose Luau names once met, because the hash lost its low bits.
#[test]
fn luau_derives_different_names_for_waits_that_differ() {
    let names = luau_fixture_value(
        r#"
        local Postretro = require("postretro")
        local names = {}
        for _, wait in { 5737, 5856 } do
          local sound = { primitive = "playSound", args = { sound = "ding" } }
          table.insert(names, Postretro.defineReaction({ Postretro.wait(wait), sound }).name)
        end
        return names
        "#,
    );
    assert_ne!(names[0], names[1]);
}
