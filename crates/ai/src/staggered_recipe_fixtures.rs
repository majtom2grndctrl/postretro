// The poise recipe the staggered-activity proofs run, as its scripts lower it:
// the marker, the knockdown graph and the policy that breaks an enemy.
// See: context/lib/entity_model.md §7c

use super::*;

/// Registered in this order, so each name's status index is its place.
pub(super) const BROKEN: u16 = 0;
/// `broken` with no duration: it holds until cleared.
pub(super) const HELD: u16 = 1;
/// The duration of `brief`: one dormant interval.
pub(super) const BRIEF_MS: usize = 500;
pub(super) const POISE_LIMIT: f32 = 60.0;
/// The recipe's stage clips, in seconds.
pub(super) const FALL_S: f32 = 0.8;
pub(super) const SIT_S: f32 = 1.2;
pub(super) const RISE_S: f32 = 1.1;

pub(super) const IDLE: &str = "idle";
pub(super) const ENGAGE: &str = "engage";
pub(super) const FALL: &str = "knockdown/stages/fall";
pub(super) const SIT: &str = "knockdown/stages/sit";
pub(super) const RISE: &str = "knockdown/stages/rise";

/// The clip each stage draws.
pub(super) const FALL_CLIP: &str = "knocked_back";
pub(super) const SIT_CLIP: &str = "sit_dazed";
pub(super) const RISE_CLIP: &str = "get_up";
/// A script's hurt clip and death clip.
pub(super) const HURT: &str = "hit_reaction";
pub(super) const DEATH: &str = "death";
/// The engaged enemy's attack.
pub(super) const BLAST: &str = "blast";
pub(super) const BLAST_COOLDOWN_MS: f32 = 500.0;

pub(super) fn has_status(name: &str) -> IrNode {
    brain_input(&format!("@status.{name}"))
}

pub(super) fn not(x: IrNode) -> IrNode {
    IrNode::Not { x: Box::new(x) }
}

pub(super) fn and(a: IrNode, b: IrNode) -> IrNode {
    IrNode::And {
        a: Box::new(a),
        b: Box::new(b),
    }
}

pub(super) fn nested(
    initial: &str,
    activities: Vec<(&str, BehaviorActivityDescriptor)>,
    transitions: Vec<(&str, Vec<GuardedRow>)>,
) -> BehaviorLayerDescriptor {
    BehaviorLayerDescriptor::Graph(BehaviorGraphEnvelope {
        rest_exits: Default::default(),
        initial: initial.to_string(),
        activities: activities
            .into_iter()
            .map(|(name, activity)| (name.to_string(), activity))
            .collect(),
        transitions: transitions
            .into_iter()
            .map(|(from, rows)| (from.to_string(), rows))
            .collect(),
    })
}

/// The recipe's `knockdown`: fall, sit while the marker lives, rise, and fall
/// again if broken while rising.
pub(super) fn knockdown(marker: &str) -> BehaviorActivityDescriptor {
    BehaviorActivityDescriptor {
        staggered: true,
        animation: None,
        motion: None,
        layers: BTreeMap::from([(
            "stages".to_string(),
            nested(
                "fall",
                vec![
                    ("fall", act(FALL_CLIP, None)),
                    ("sit", act(SIT_CLIP, None)),
                    ("rise", act(RISE_CLIP, None)),
                ],
                vec![
                    ("fall", vec![edge("sit", guard_done())]),
                    ("sit", vec![edge("rise", not(has_status(marker)))]),
                    ("rise", vec![edge("fall", has_status(marker))]),
                ],
            ),
        )]),
        ..act(FALL_CLIP, None)
    }
}

/// The recipe's graph around it, on `marker`: `idle` engages a target, `engage`
/// attacks it from where it stands and leaves on losing it, `"*"` reads the
/// marker, and the knockdown ends once the marker is gone and the rise is over.
pub(super) fn recipe_on(marker: &str) -> BehaviorGraphDescriptor {
    let mut blast = crate::body_strike_attack(JAB_DAMAGE, 50.0, BLAST_COOLDOWN_MS);
    blast.strike.as_mut().unwrap().name = "blastStrike".to_string();
    clip_graph(
        IDLE,
        vec![
            (IDLE, act("idle", None)),
            (ENGAGE, act("aim", Some(untimed(BLAST)))),
            ("knockdown", knockdown(marker)),
        ],
        vec![
            ("*", vec![edge("knockdown", has_status(marker))]),
            (
                IDLE,
                vec![edge(ENGAGE, brain_input(BRAIN_HAS_TARGET_INPUT))],
            ),
            (
                ENGAGE,
                vec![edge(IDLE, not(brain_input(BRAIN_HAS_TARGET_INPUT)))],
            ),
            (
                "knockdown",
                vec![edge(ENGAGE, and(not(has_status(marker)), guard_done()))],
            ),
        ],
        vec![(BLAST, blast)],
    )
    .validate()
    .expect("the recipe loads")
}

pub(super) fn recipe() -> BehaviorGraphDescriptor {
    recipe_on("broken")
}

/// `recipe_on("held")` with the knockdown inside `engage`, which offers its
/// attack around it.
pub(super) fn nested_recipe() -> BehaviorGraphDescriptor {
    let mut graph = recipe_on("held");
    graph.envelope.transitions.remove("*");
    graph.envelope.transitions.remove("knockdown");
    let down = graph.envelope.activities.remove("knockdown").unwrap();
    let mut engage = act("aim", None);
    // A composite's motion is its `move` layer's, or its leaves' own.
    engage.motion = None;
    engage.layers.insert(
        "offense".to_string(),
        BehaviorLayerDescriptor::Selector(vec![BehaviorSelectorEntry::Row(BehaviorSelectorRow {
            when: None,
            motion: None,
            action: Some(untimed(BLAST)),
        })]),
    );
    engage.layers.insert(
        "combat".to_string(),
        nested(
            "stand",
            vec![("stand", act("aim", None)), ("knockdown", down)],
            vec![
                ("*", vec![edge("knockdown", has_status("held"))]),
                (
                    "knockdown",
                    vec![edge("stand", and(not(has_status("held")), guard_done()))],
                ),
            ],
        ),
    );
    graph.envelope.activities.insert(ENGAGE.to_string(), engage);
    graph.validate().expect("the nested recipe loads")
}

fn policy_input(name: &str) -> serde_json::Value {
    serde_json::json!({ "op": "input", "name": name })
}

fn policy_number(value: f32) -> serde_json::Value {
    serde_json::json!({ "op": "const", "value": value })
}

pub(super) fn on_target(primitive: &str, args: serde_json::Value) -> serde_json::Value {
    serde_json::json!({ "primitive": primitive, "target": "@impact.target", "args": args })
}

pub(super) fn apply_broken() -> serde_json::Value {
    on_target(
        "applyStatus",
        serde_json::json!({ "status": { "kind": "status", "name": "broken" } }),
    )
}

pub(super) fn play_anim(clip: &str) -> serde_json::Value {
    on_target("playAnim", serde_json::json!({ "clip": clip }))
}

/// A policy for enemies tagged `tag`.
pub(super) fn policy(
    id: &str,
    tag: &str,
    effects: Vec<serde_json::Value>,
) -> ImpactEventDescriptor {
    ImpactEventDescriptor {
        id: id.to_string(),
        is_override: false,
        levels: Vec::new(),
        filter_tag: Some(tag.to_string()),
        policy: effects,
    }
}

/// The recipe's poise policy, as both SDKs build it: a hit on a standing champion adds to its total,
/// and one that reaches the limit empties it and applies the marker.
pub(super) fn poise() -> ImpactEventDescriptor {
    use serde_json::json;
    let total = json!({
        "op": "add",
        "a": policy_input("@state.poise"),
        "b": policy_input("@impact.amount"),
    });
    // The SDK writes an impact guard's `and` and `not` as `select`.
    let both = |cond: &serde_json::Value, then: serde_json::Value| {
        let otherwise = json!({ "op": "const", "value": false });
        json!({ "op": "select", "cond": cond, "a": then, "b": otherwise })
    };
    let standing = both(
        &json!({ "op": "gt", "a": policy_input("@impact.healthAfter"), "b": policy_number(0.0) }),
        json!({
            "op": "select",
            "cond": policy_input("@status.broken"),
            "a": { "op": "const", "value": false },
            "b": { "op": "const", "value": true },
        }),
    );
    let group = |compare: &str, effects: Vec<serde_json::Value>| {
        let reaches = json!({ "op": compare, "a": total, "b": policy_number(POISE_LIMIT) });
        json!({ "when": both(&standing, reaches), "do": effects })
    };
    let set_poise = |value: serde_json::Value| {
        on_target("setState", json!({ "name": "poise", "value": value }))
    };
    policy(
        "poise",
        "champion",
        vec![
            group("lt", vec![set_poise(total.clone())]),
            group("ge", vec![set_poise(policy_number(0.0)), apply_broken()]),
        ],
    )
}
