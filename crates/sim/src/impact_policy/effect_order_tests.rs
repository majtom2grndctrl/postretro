// One hit's effects apply as authored, whatever their kind: through one group,
// across groups and across policies.
// See: context/lib/scripting.md §2 (Impact-policy evaluation)

use std::collections::HashMap;

use postretro_entities::components::brain::BrainComponent;
use postretro_entities::components::health::DamageProducer;
use postretro_entities::components::mesh::{
    AnimationState, DEFAULT_CROSSFADE_MS, InterruptPolicy, MeshAnimation, MeshComponent,
};
use postretro_entities::{EntityId, EntityRegistry};
use serde_json::json;

use super::tests::{evaluate_pending, event, hit_from, number, target};
use super::*;

/// A target no script switch reaches while it lives: its brain is staggered.
/// So a `playAnim` draws only once an earlier effect has emptied its health.
fn staggered_target(ctx: &ScriptCtx) -> EntityId {
    let target = target(ctx, &["crate"]);
    let graph = serde_json::from_value(json!({
        "initial": "down",
        "moveSpeed": 1.0,
        "activities": { "down": { "animation": "down", "motion": "hold", "staggered": true } },
        "transitions": {},
    }))
    .unwrap();
    let states = ["down", "early", "late"]
        .into_iter()
        .enumerate()
        .map(|(index, name)| {
            let state = AnimationState {
                clip: name.into(),
                looping: true,
                crossfade_ms: DEFAULT_CROSSFADE_MS,
                interrupt: InterruptPolicy::Smooth,
                travel_speed: None,
                max_playback_rate: None,
                scale_with_speed: true,
                playback_rate: None,
                clip_index: Some(index),
                glow: None,
            };
            (name.to_string(), state)
        })
        .collect::<HashMap<_, _>>();
    let mut registry = ctx.registry.borrow_mut();
    registry
        .set_component(target, BrainComponent::from_graph(&graph))
        .unwrap();
    registry
        .set_component(
            target,
            MeshComponent {
                model: "crate".into(),
                animation: Some(MeshAnimation::new(states, "down".into())),
                origin_offset: glam::Vec3::ZERO,
                shadow_bias_scale: 1.0,
                shadow_only: false,
                attachments: Vec::new(),
                pose_inputs: None,
                body_frame: Default::default(),
                glow: None,
            },
        )
        .unwrap();
    target
}

fn drawn(registry: &EntityRegistry, target: EntityId) -> String {
    registry
        .get_component::<MeshComponent>(target)
        .unwrap()
        .animation
        .as_ref()
        .unwrap()
        .current_state
        .clone()
}

fn play(clip: &str) -> Value {
    json!({ "primitive": "playAnim", "target": "@impact.target", "args": { "clip": clip } })
}

fn kill() -> Value {
    json!({ "primitive": "setHealth", "target": "@impact.target", "args": { "value": number(0.0) } })
}

/// `effects` one way each: in one group, in a group apiece, and in a policy
/// apiece.
fn arrangements(effects: &[Value]) -> [(&'static str, Vec<ImpactEventDescriptor>); 3] {
    let group = |effect: &Value| json!({ "do": [effect] });
    [
        (
            "one group",
            vec![event("only", "crate", vec![json!({ "do": effects })])],
        ),
        (
            "a group apiece",
            vec![event("only", "crate", effects.iter().map(group).collect())],
        ),
        (
            "a policy apiece",
            effects
                .iter()
                .enumerate()
                .map(|(index, effect)| {
                    event(&format!("policy-{index}"), "crate", vec![effect.clone()])
                })
                .collect(),
        ),
    ]
}

#[test]
fn effects_of_every_kind_apply_as_authored() {
    for (effects, expected) in [
        // The clip meets a living target, and is ignored.
        (vec![play("early"), kill()], "down"),
        (vec![kill(), play("late")], "late"),
        // An effect between two clips divides them.
        (vec![play("late"), kill(), play("early")], "early"),
        (vec![kill(), play("early"), play("late")], "late"),
    ] {
        for (label, policies) in arrangements(&effects) {
            let ctx = ScriptCtx::new();
            let mut runtime = ImpactPolicyRuntime::new(ctx.clone());
            runtime.replace_global_events(policies);
            assert!(!runtime.policies.is_empty(), "fixture: the policies bind");
            // The planned list is reused, so a second hit starts it empty.
            for hit in ["first", "second"] {
                let target = staggered_target(&ctx);
                hit_from(&ctx, target, None, DamageProducer::InTick);
                evaluate_pending(&ctx, &mut runtime);
                assert_eq!(
                    drawn(&ctx.registry.borrow(), target),
                    expected,
                    "{label}, {hit} hit: {effects:?}"
                );
            }
        }
    }
}

// Order moves what an effect meets, never what it reads: each operand is frozen
// before the first effect applies.
#[test]
fn an_earlier_effect_never_feeds_a_later_operand() {
    let ctx = ScriptCtx::new();
    let target = target(&ctx, &["crate"]);
    let mut runtime = ImpactPolicyRuntime::new(ctx.clone());
    let write = |name: &str, value: Value| {
        json!({
            "primitive": "setState",
            "target": "@impact.target",
            "args": { "name": name, "value": value },
        })
    };
    let read = json!({ "op": "input", "name": "@state.first" });
    runtime.replace_global_events(vec![event(
        "only",
        "crate",
        vec![
            write("first", number(5.0)),
            write("second", read.clone()),
            json!({
                "when": { "op": "gt", "a": read, "b": number(0.0) },
                "do": [write("third", number(1.0))],
            }),
        ],
    )]);
    hit_from(&ctx, target, None, DamageProducer::InTick);
    evaluate_pending(&ctx, &mut runtime);
    let registry = ctx.registry.borrow();
    let state = registry
        .get_component::<EntityStateComponent>(target)
        .unwrap();
    assert_eq!(
        ["first", "second", "third"].map(|name| state.get(name)),
        [5.0, 0.0, 0.0]
    );
}
