// E10 Scripting surface examples in both runtimes. Attack budget (row S1): the
// token module, the `defineMod` registration with its `arena` profile, the
// reference enemy's draws, the rifle trooper's strafe-burst-reposition graph,
// and the level script's `arena.start` reaction parse identically. Clip-timed
// attacks (row Surf 1): a jab fired `at` a clip event that leaves on
// `brain.animationDone` lowers identically.
// See: context/lib/scripting.md §2 (Attack token declarations) · context/lib/entity_model.md §7c

use std::fs;

use postretro_foundation::attack_budget::TokenBudget;
use postretro_foundation::{ActionVerb, BRAIN_ANIMATION_DONE_INPUT, IrNode};

use super::tests::temp_mod_root;
use super::*;
use crate::data_descriptors::{
    ReactionDescriptor, named_reaction_from_js, named_reaction_from_lua,
};
use crate::primitive_adapters::{JsonValue, WorldQueryFilterInput};
use crate::primitives_registry::{ContextScope, PrimitiveRegistry};
use crate::quickjs::QuickJsSubsystem;

const POOL_ID: u32 = 23;

const BUDGET_TS: &str = r#"
import { defineAttackToken } from "postretro";
// budget.ts — tokens named by their bindings; each object is the token's default budget
export const melee  = defineAttackToken({ limit: 3 });
export const ranged = defineAttackToken({ limit: 2 });
export const heavy  = defineAttackToken({ limit: 1, refreshMs: 4000 });
"#;

const START_SCRIPT_TS: &str = r#"
import { attackTurnFree, brain, defineAttack, defineEntity, defineMod, defineStrike } from "postretro";
import { heavy, melee, ranged } from "./budget";

const rifle = defineEntity({ canonicalName: "squad_rifle", components: { weapon: {} } });

const jabStrike = defineStrike({ arc: 90, reach: 2, damage: 8 });
const slamStrike = defineStrike({ arc: 140, reach: 3.5, damage: 14 });
const jab = defineAttack({ draws: [melee], strike: jabStrike, cooldownMs: 1200 });
const slam = defineAttack({ draws: [melee.with({ cost: 2 }), heavy], strike: slamStrike, cooldownMs: 1800 });
const shoot = defineAttack({ draws: [ranged], weapon: rifle, standoffDistance: 6 });

export default defineMod({
  name: "Surface", id: "e10.surface", version: "1",
  attackTokens: [melee, ranged, heavy],
  attackBudgets: {
    arena: [melee.with({ limit: 1 }), ranged.with({ limit: 1 })],
  },
  entities: [
    { canonicalName: "reference_enemy", components: { behavior: {
      initial: "engage", moveSpeed: 3,
      attacks: [jab, slam],
      activities: {
        engage: { animation: "walk", motion: "chaseTarget", action: { attack: jab } },
      },
      transitions: {},
    } } },
    { canonicalName: "rifle_trooper", components: { behavior: {
      initial: "engage", moveSpeed: 4,
      activities: {
        engage: {
          animation: "walk",
          layers: {
            offense: {
              initial: "wait",
              activities: {
                wait:  { animation: "walk", motion: "strafe" },
                burst: { animation: "idle_aiming", motion: "hold", action: { attack: shoot }, attackTurn: shoot },
                move:  { animation: "run", motion: "reposition", facing: "travel",
                         reposition: { arc: [60, 120] } },
              },
              transitions: {
                wait:  [{ to: "burst", when: attackTurnFree(shoot).and(brain.targetVisible) }],
                burst: [{ to: "move", when: brain.attacksFiredInActivity.ge(1).and(brain.timeInActivityMs.ge(900)) },
                        { to: "wait", when: brain.hasAttackTurn.not().and(brain.timeInActivityMs.ge(100)) }],
                move:  [{ to: "wait", when: brain.timeInActivityMs.ge(1500) }],
              },
            },
          },
        },
      },
      transitions: {},
    } } },
  ],
});
"#;

const BUDGET_LUAU: &str = r#"
return {
  melee = defineAttackToken("melee", { limit = 3 }),
  ranged = defineAttackToken("ranged", { limit = 2 }),
  heavy = defineAttackToken("heavy", { limit = 1, refreshMs = 4000 }),
}
"#;

const START_SCRIPT_LUAU: &str = r#"
local Budget = require("./budget.luau")
local melee, ranged, heavy = Budget.melee, Budget.ranged, Budget.heavy

local rifle = defineEntity({ canonicalName = "squad_rifle", components = { weapon = {} } })

local jabStrike = defineStrike("jabStrike", { arc = 90, reach = 2, damage = 8 })
local slamStrike = defineStrike("slamStrike", { arc = 140, reach = 3.5, damage = 14 })
local jab = defineAttack("jab", { draws = { melee }, strike = jabStrike, cooldownMs = 1200 })
local slam = defineAttack("slam", { draws = { melee:with({ cost = 2 }), heavy }, strike = slamStrike, cooldownMs = 1800 })
local shoot = defineAttack("shoot", { draws = { ranged }, weapon = rifle, standoffDistance = 6 })

return defineMod({
  name = "Surface", id = "e10.surface", version = "1",
  attackTokens = { melee, ranged, heavy },
  attackBudgets = {
    arena = { melee:with({ limit = 1 }), ranged:with({ limit = 1 }) },
  },
  entities = {
    { canonicalName = "reference_enemy", components = { behavior = {
      initial = "engage", moveSpeed = 3,
      attacks = { jab, slam },
      activities = {
        engage = { animation = "walk", motion = "chaseTarget", action = { attack = jab } },
      },
      transitions = {},
    } } },
    { canonicalName = "rifle_trooper", components = { behavior = {
      initial = "engage", moveSpeed = 4,
      activities = {
        engage = {
          animation = "walk",
          layers = {
            offense = {
              initial = "wait",
              activities = {
                wait = { animation = "walk", motion = "strafe" },
                burst = { animation = "idle_aiming", motion = "hold", action = { attack = shoot }, attackTurn = shoot },
                move = { animation = "run", motion = "reposition", facing = "travel",
                         reposition = { arc = { 60, 120 } } },
              },
              transitions = {
                wait = { { to = "burst", when = attackTurnFree(shoot)["and"](attackTurnFree(shoot), brain.targetVisible) } },
                burst = {
                  { to = "move", when = brain.attacksFiredInActivity:ge(1)["and"](brain.attacksFiredInActivity:ge(1), brain.timeInActivityMs:ge(900)) },
                  { to = "wait", when = brain.hasAttackTurn["not"](brain.hasAttackTurn)["and"](brain.hasAttackTurn["not"](brain.hasAttackTurn), brain.timeInActivityMs:ge(100)) },
                },
                move = { { to = "wait", when = brain.timeInActivityMs:ge(1500) } },
              },
            },
          },
        },
      },
      transitions = {},
    } } },
  },
})
"#;

// level script (setupLevel) — the reaction a trigger or script fires.
const ARENA_START_TS: &str = r#"
import { defineReaction, getMapEntities } from "postretro";
(globalThis as any).__arenaStart = defineReaction("arena.start", {
  sequence: getMapEntities("attackPool", { tag: "arena" }).flatMap((p) => p.start()),
});
"#;

const ARENA_START_LUAU: &str = r#"
local steps = {}
for _, p in ipairs(getMapEntities("attackPool", { tag = "arena" })) do
  table.insert(steps, p:start())
end
return defineReaction("arena.start", { sequence = steps })
"#;

fn bundle_typescript(label: &str, modules: &[(&str, &str)]) -> String {
    let dir = temp_mod_root(&format!("surface_ts_{label}"));
    for (file, source) in modules {
        fs::write(dir.join(file), source).expect("TypeScript module writes");
    }
    let entry = fs::canonicalize(dir.join(modules[0].0)).expect("entry exists");
    postretro_script_compiler::bundle_entry(&entry).expect("the surface example bundles")
}

fn built(label: &str, files: &[(&str, &str)]) -> Box<transfer::StagedManifest> {
    let dir = temp_mod_root(&format!("surface_{label}"));
    for (file, source) in files {
        fs::write(dir.join(file), source).expect("fixture should be written");
    }
    let result = build_staged_manifest(&dir, 1, &StagedManifestBuildConfig::default());
    match result.status {
        StagedManifestBuildStatus::Built(manifest) => manifest,
        other => panic!("{label} must build: {other:?} {:?}", result.diagnostics),
    }
}

/// A registry whose `worldQuery` answers one attack pool tagged `arena`, so
/// `getMapEntities("attackPool")` wraps a real member handle.
fn arena_registry() -> PrimitiveRegistry {
    let mut registry = PrimitiveRegistry::new();
    registry
        .register(
            "worldQuery",
            |filter: WorldQueryFilterInput| -> Result<JsonValue, ScriptError> {
                Ok(JsonValue(match filter.component.as_str() {
                    "attack_pool" => serde_json::json!([{
                        "id": POOL_ID,
                        "position": { "x": 0, "y": 0, "z": 0 },
                        "tags": ["arena"],
                    }]),
                    _ => serde_json::json!([]),
                }))
            },
        )
        .scope(ContextScope::Both)
        .param("filter", "WorldQueryFilter")
        .finish();
    registry
}

const HELD_GUARD_TS: &str = r#"
import { brain, defineAttack, defineEntity, defineMod } from "postretro";

const rifle = defineEntity({ canonicalName: "squad_rifle", components: { weapon: {} } });
const shoot = defineAttack({ weapon: rifle, standoffDistance: 6 });

export default defineMod({
  name: "Held", id: "e10.held", version: "1",
  entities: [
    { canonicalName: "gunner", components: { behavior: {
      initial: "fire", moveSpeed: 3,
      attacks: [shoot],
      activities: {
        fire: { animation: "walk", motion: "hold", action: { attack: shoot } },
        move: { animation: "walk", motion: "chaseTarget" },
      },
      transitions: {
        fire: [{ to: "move", when: brain.attacksFiredInActivity.ge(1).or(brain.attacksHeldInActivity.ge(1)) }],
      },
    } } },
  ],
});
"#;

const HELD_GUARD_LUAU: &str = r#"
local rifle = defineEntity({ canonicalName = "squad_rifle", components = { weapon = {} } })
local shoot = defineAttack("shoot", { weapon = rifle, standoffDistance = 6 })

return defineMod({
  name = "Held", id = "e10.held", version = "1",
  entities = {
    { canonicalName = "gunner", components = { behavior = {
      initial = "fire", moveSpeed = 3,
      attacks = { shoot },
      activities = {
        fire = { animation = "walk", motion = "hold", action = { attack = shoot } },
        move = { animation = "walk", motion = "chaseTarget" },
      },
      transitions = {
        fire = { { to = "move", when = brain.attacksFiredInActivity:ge(1)["or"](brain.attacksFiredInActivity:ge(1), brain.attacksHeldInActivity:ge(1)) } },
      },
    } } },
  },
})
"#;

// A guard on `brain.attacksHeldInActivity` lowers to the same descriptor in
// both runtimes, and reads the new `@brain.attacksHeldInActivity` input.
#[test]
fn a_guard_on_attacks_held_in_activity_lowers_identically_in_both_runtimes() {
    let ts = built(
        "held_ts",
        &[(
            "start-script.js",
            &bundle_typescript("held", &[("start-script.ts", HELD_GUARD_TS)]),
        )],
    );
    let luau = built("held_luau", &[("start-script.luau", HELD_GUARD_LUAU)]);
    assert_eq!(ts.entities, luau.entities);
    let debug = format!("{:?}", ts.entities);
    assert!(
        debug.contains(postretro_foundation::BRAIN_ATTACKS_HELD_IN_ACTIVITY_INPUT),
        "the guard reads the held input: {debug}"
    );
}

// S1: the Scripting surface example parses identically in TypeScript and
// Luau: one registration of the three tokens and the `arena` profile, the same
// reference enemy and rifle trooper descriptors, and an `arena.start` that
// starts the one tagged pool.
#[test]
fn scripting_surface_example_parses_identically_in_both_runtimes() {
    let ts = built(
        "ts",
        &[(
            "start-script.js",
            &bundle_typescript(
                "manifest",
                &[
                    ("start-script.ts", START_SCRIPT_TS),
                    ("budget.ts", BUDGET_TS),
                ],
            ),
        )],
    );
    let luau = built(
        "luau",
        &[
            ("start-script.luau", START_SCRIPT_LUAU),
            ("budget.luau", BUDGET_LUAU),
        ],
    );
    assert_eq!(ts.attack_budgets, luau.attack_budgets);
    assert_eq!(ts.entities, luau.entities);

    let tokens = &ts.attack_budgets;
    let declared: Vec<TokenBudget> = tokens.declared_budgets().collect();
    let budget = |name: &str| declared[usize::from(tokens.token_index(name).unwrap())];
    assert_eq!(
        budget("melee"),
        TokenBudget {
            limit: 3,
            refresh_ms: 0.0
        }
    );
    assert_eq!(
        budget("ranged"),
        TokenBudget {
            limit: 2,
            refresh_ms: 0.0
        }
    );
    assert_eq!(
        budget("heavy"),
        TokenBudget {
            limit: 1,
            refresh_ms: 4000.0
        }
    );
    let arena = tokens
        .profile_budgets("arena")
        .expect("the `arena` profile");
    let melee = usize::from(tokens.token_index("melee").unwrap());
    let ranged = usize::from(tokens.token_index("ranged").unwrap());
    let heavy = usize::from(tokens.token_index("heavy").unwrap());
    assert_eq!((arena[melee].limit, arena[ranged].limit), (1, 1));
    assert_eq!(
        arena[heavy], declared[heavy],
        "a token the profile leaves out"
    );

    let registry = arena_registry();
    let bundled = bundle_typescript("reaction", &[("arena.ts", ARENA_START_TS)]);
    let subsystem = QuickJsSubsystem::new(&registry, &QuickJsConfig::default()).unwrap();
    let ts_reaction = subsystem.definition_ctx().with(|ctx| {
        run_script::<()>(&ctx, &bundled, "arena.js").expect("the level script evaluates");
        let value: rquickjs::Value = ctx.globals().get("__arenaStart").unwrap();
        named_reaction_from_js(&ctx, value).expect("arena.start parses")
    });
    let primitives: Vec<_> = registry.iter().cloned().collect();
    let lua = crate::luau::build_lua_state(&primitives, None, None).expect("luau state");
    let value: mlua::Value = lua
        .load(ARENA_START_LUAU)
        .set_name("arena.luau")
        .eval()
        .expect("the level script evaluates");
    let luau_reaction = named_reaction_from_lua(value).expect("arena.start parses");
    assert_eq!(ts_reaction, luau_reaction);
    assert_eq!(ts_reaction.name, "arena.start");
    let ReactionDescriptor::Sequence(steps) = &ts_reaction.descriptor else {
        panic!("arena.start is a sequence: {:?}", ts_reaction.descriptor);
    };
    assert_eq!(
        steps.len(),
        1,
        "one step for the one tagged pool: {steps:?}"
    );
    let step = format!("{:?}", steps[0]);
    assert!(
        step.contains("startAttackPool") && step.contains(&POOL_ID.to_string()),
        "arena.start starts the tagged pool: {step}"
    );
}

const CLIP_TIMED_TS: &str = r#"
import { attackTurnFree, brain, defineAttack, defineMod, defineStrike } from "postretro";

const jabStrike = defineStrike({ arc: 90, reach: 2, damage: 8 });
const jab = defineAttack({ strike: jabStrike, cooldownMs: 1200 });

const jabs = {
  initial: "stalk",
  moveSpeed: 3,
  activities: {
    stalk: { animation: "walk" },
    jab: {
      animation: "attack_jab",                   // a state playing clip "punch"
      action: { attack: jab, at: "hit" },        // fires when punch reaches `hit`;
    },                                           // holds the jab's turn from entry
  },
  transitions: {
    stalk: [{ to: "jab", when: brain.targetDistance.le(2).and(attackTurnFree(jab)) }],
    jab: [{ to: "stalk", when: brain.animationDone }], // the punch has played through
  },
};

export default defineMod({
  name: "Clip timed", id: "e10.clip-timed", version: "1",
  entities: [{ canonicalName: "brute", components: { behavior: jabs } }],
});
"#;

const CLIP_TIMED_LUAU: &str = r#"
local inReach = brain.targetDistance:le(2)
local jabStrike = defineStrike("jabStrike", { arc = 90, reach = 2, damage = 8 })
local jab = defineAttack("jab", { strike = jabStrike, cooldownMs = 1200 })

local jabs = {
  initial = "stalk",
  moveSpeed = 3,
  activities = {
    stalk = { animation = "walk" },
    jab = {
      animation = "attack_jab",                  -- a state playing clip "punch"
      action = { attack = jab, at = "hit" },     -- fires when punch reaches `hit`;
    },                                           -- holds the jab's turn from entry
  },
  transitions = {
    stalk = { { to = "jab", when = inReach["and"](inReach, attackTurnFree(jab)) } },
    jab = { { to = "stalk", when = brain.animationDone } }, -- the punch has played through
  },
}

return defineMod({
  name = "Clip timed", id = "e10.clip-timed", version = "1",
  entities = { { canonicalName = "brute", components = { behavior = jabs } } },
})
"#;

// Surf 1 (lowering half): the clip-timed jab lowers identically in TypeScript
// and Luau, its action carrying `at`, its implied turn mark set, and its exit
// reading `brain.animationDone`.
#[test]
fn clip_timed_surface_example_lowers_identically_in_both_runtimes() {
    let ts = built(
        "clip_timed_ts",
        &[(
            "start-script.js",
            &bundle_typescript("clip_timed", &[("start-script.ts", CLIP_TIMED_TS)]),
        )],
    );
    let luau = built("clip_timed_luau", &[("start-script.luau", CLIP_TIMED_LUAU)]);
    assert_eq!(ts.entities, luau.entities);

    let behavior = ts.entities[0]
        .behavior
        .as_ref()
        .expect("the brute has a behavior");
    let jab = &behavior.envelope.activities["jab"];
    assert_eq!(
        jab.action,
        Some(ActionVerb::Attack {
            name: "jab".to_string(),
            at: Some("hit".to_string()),
            at_default: false,
        })
    );
    assert_eq!(
        jab.attack_turn.as_deref(),
        Some("jab"),
        "`at` implies the jab's turn mark"
    );
    assert_eq!(
        behavior.envelope.transitions["jab"][0].when,
        IrNode::Input {
            name: BRAIN_ANIMATION_DONE_INPUT.to_string(),
            owner: None,
        }
    );
}

const TICK_SCHEDULING_TS: &str = r#"
import { brain, defineMod } from "postretro";

const sentry = {
  initial: "idle",
  moveSpeed: 3,
  engagementRadius: 4,
  tacticalRange: 60,      // optional, metres, default 100: beyond it the NPC heads for its target
  awareness: { fillMs: 300, drainMs: 4000 },  // optional: a sharp-eyed sentry that stays suspicious
  alwaysActive: true,     // optional: true keeps it simulated at full rate when unseen (the brief's example shows false; authored true here so a dropped field cannot pass)
  activities: {
    idle: { animation: "idle", motion: "hold" },
    lookAround: { animation: "look", motion: "hold" },
  },
  transitions: {
    // a guard reading the meter: turn to look while half aware, before the NPC acquires
    idle: [{ to: "lookAround", when: brain.awareness.ge(0.5) }],
  },
};

export default defineMod({
  name: "Tick scheduling", id: "e10.tick-scheduling", version: "1",
  entities: [{ canonicalName: "sentry", components: { behavior: sentry } }],
});
"#;

const TICK_SCHEDULING_LUAU: &str = r#"
local sentry = {
  initial = "idle",
  moveSpeed = 3,
  engagementRadius = 4,
  tacticalRange = 60,
  awareness = { fillMs = 300, drainMs = 4000 },
  alwaysActive = true, -- the brief's example shows false; authored true here so a dropped field cannot pass
  activities = {
    idle = { animation = "idle", motion = "hold" },
    lookAround = { animation = "look", motion = "hold" },
  },
  transitions = {
    idle = { { to = "lookAround", when = brain.awareness:ge(0.5) } },
  },
}

return defineMod({
  name = "Tick scheduling", id = "e10.tick-scheduling", version = "1",
  entities = { { canonicalName = "sentry", components = { behavior = sentry } } },
})
"#;

// AC 5, 23, 36: the AI tick scheduling surface example (tactical range,
// awareness, always active, and a guard on `brain.awareness`) lowers to the
// same descriptor in TypeScript and Luau.
#[test]
fn the_ai_tick_scheduling_surface_example_lowers_identically_in_both_authorings() {
    let ts = built(
        "tick_scheduling_ts",
        &[(
            "start-script.js",
            &bundle_typescript(
                "tick_scheduling",
                &[("start-script.ts", TICK_SCHEDULING_TS)],
            ),
        )],
    );
    let luau = built(
        "tick_scheduling_luau",
        &[("start-script.luau", TICK_SCHEDULING_LUAU)],
    );
    assert_eq!(ts.entities, luau.entities);

    let behavior = ts.entities[0]
        .behavior
        .as_ref()
        .expect("the sentry has a behavior");
    assert_eq!(behavior.ai.tactical_range, Some(60.0));
    assert_eq!(
        behavior.ai.awareness,
        Some(postretro_foundation::AwarenessDescriptor {
            fill_ms: 300.0,
            drain_ms: 4000.0,
        })
    );
    // Authored `true` in both (the brief's example shows `false`) so a runtime
    // that dropped the field would fail here instead of passing on the default.
    assert!(behavior.ai.always_active);
    let luau_behavior = luau.entities[0]
        .behavior
        .as_ref()
        .expect("the Luau sentry has a behavior");
    assert!(luau_behavior.ai.always_active);
    assert_eq!(behavior.ai.always_active, luau_behavior.ai.always_active);
    assert_eq!(behavior.engagement_radius, Some(4.0));
    let guard = &behavior.envelope.transitions["idle"][0];
    assert_eq!(guard.to, "lookAround");
    assert_eq!(
        guard.when,
        IrNode::Ge {
            a: Box::new(IrNode::Input {
                name: postretro_foundation::BRAIN_AWARENESS_INPUT.to_string(),
                owner: None,
            }),
            b: Box::new(IrNode::Const {
                value: postretro_foundation::IrValue::Number(0.5),
            }),
        }
    );
}

// --- specular-texel-sharpness: the `render.specular.style` example ----------

const SPECULAR_EXAMPLE_TS: &str = r#"
export default defineMod({
  id: "my-game",
  name: "My Game",
  version: "1.0.0",
  render: {
    // "pixel" (default): one highlight per texel. "smooth": per-pixel highlights.
    specular: { style: "smooth" },
  },
});
"#;

const SPECULAR_EXAMPLE_LUAU: &str = r#"
return defineMod({
  id = "my-game",
  name = "My Game",
  version = "1.0.0",
  render = {
    -- "pixel" (default): one highlight per texel. "smooth": per-pixel highlights.
    specular = { style = "smooth" },
  },
})
"#;

// AC 18: the scripting-surface example, built as a staged fixture manifest in
// TypeScript and Luau, selects smooth in both, warns nowhere, and leaves every
// other render field at its default.
#[test]
fn the_specular_style_surface_example_selects_smooth_in_both_runtimes() {
    use crate::runtime::{ModRenderProfile, ModSpecularProfile, ModSpecularStyle};
    let bundled = bundle_typescript(
        "specular_example",
        &[("start-script.ts", SPECULAR_EXAMPLE_TS)],
    );
    let capture = postretro_test_log_capture::LogCapture::start();
    let ts = built("specular_example_ts", &[("start-script.js", &bundled)]);
    let luau = built(
        "specular_example_luau",
        &[("start-script.luau", SPECULAR_EXAMPLE_LUAU)],
    );
    let expected = ModRenderProfile {
        specular: ModSpecularProfile {
            style: ModSpecularStyle::Smooth,
        },
        ..ModRenderProfile::default()
    };
    assert_eq!(ts.render, expected);
    assert_eq!(luau.render, expected);
    assert!(
        capture
            .records()
            .iter()
            .all(|record| record.level > log::Level::Warn),
        "the example warns nowhere: {:?}",
        capture.records()
    );
}
