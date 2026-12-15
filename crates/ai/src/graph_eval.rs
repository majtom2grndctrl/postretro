// Recursive behavior-statechart evaluation and the verb resolvers used by the
// AI tick. The transition ordering contract lives entirely in
// `select_transitions`.

use postretro_entities::components::brain::BrainComponent;
#[cfg(test)]
use postretro_foundation::BehaviorGraphDescriptor;
use postretro_foundation::{
    ActionVerb, BehaviorActivityDescriptor, BehaviorLayerDescriptor, BehaviorSelectorEntry,
    FacingPolicy, IrValue, MotionVerb, RepositionParams, eval_value, is_locomotion_activity,
    rest_animation,
};

use super::brain_programs::{BoundLayer, BrainEntityPrograms};
use super::brain_scope::{BrainScope, ScopeRelativeValues, SelectorLayer as Layer};
use super::engine_floor::SteeringIntent;

mod availability;
mod transitions;
#[cfg(test)]
pub(crate) use transitions::select_transition_path;
pub(crate) use transitions::select_transitions;

type SelectorLayer<'a> = (
    &'a [BehaviorSelectorEntry],
    &'a [Option<postretro_foundation::BoundProgram<BrainScope>>],
);

/// Resolve a move selector (first matching row, then trailing fallback) or the
/// active leaf's direct motion. Selectors are per-tick policy; they do not
/// enter a state or mutate the path.
pub(super) fn motion_for_path(
    bound: &BrainEntityPrograms,
    scope: &mut BrainScope,
    brain: &BrainComponent,
) -> Option<MotionVerb> {
    resolved_motion(bound, scope, brain).map(|motion| motion.verb)
}

/// The path's motion and where it came from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ResolvedMotion {
    pub(super) verb: MotionVerb,
    /// Depth of the activity that supplied it, by its own `motion` or its
    /// `move` selector. An entry at or above it re-enters the motion.
    pub(super) depth: usize,
    /// `reposition` bounds: the supplying activity's own, or the defaults for
    /// a selector-supplied `reposition`.
    pub(super) reposition: RepositionParams,
}

/// [`motion_for_path`] plus the supplying depth and `reposition` bounds.
pub(super) fn resolved_motion(
    bound: &BrainEntityPrograms,
    scope: &mut BrainScope,
    brain: &BrainComponent,
) -> Option<ResolvedMotion> {
    for depth in (0..brain.active_depth()).rev() {
        let (_, activity) = brain.activity_at_depth(depth)?;
        if let Some(verb) = activity.motion {
            return Some(ResolvedMotion {
                verb,
                depth,
                reposition: activity.reposition.unwrap_or_default(),
            });
        }
        if let Some(verb) = selector_motion(bound, scope, brain, depth, activity) {
            return Some(ResolvedMotion {
                verb,
                depth,
                reposition: RepositionParams::default(),
            });
        }
    }
    None
}

/// The authored `facing` of the deepest active activity that declares one. An
/// activity's `facing` covers the motion its own selector layer supplies, and
/// any deeper activity that names none.
pub(super) fn authored_facing(brain: &BrainComponent) -> Option<FacingPolicy> {
    (0..brain.active_depth())
        .rev()
        .find_map(|depth| brain.activity_at_depth(depth)?.1.facing)
}

/// The `speed` multiplier of the deepest active activity that sets one, so an
/// inner activity overrides an outer one and one without a `speed` inherits
/// its nearest ancestor's; 1 when none on the path sets one.
pub(super) fn speed_for_path(brain: &BrainComponent) -> f32 {
    (0..brain.active_depth())
        .rev()
        .find_map(|depth| brain.activity_at_depth(depth)?.1.speed)
        .unwrap_or(1.0)
}

pub(super) fn action_for_path<'a>(
    bound: &'a BrainEntityPrograms,
    scope: &mut BrainScope,
    brain: &'a BrainComponent,
) -> Option<&'a ActionVerb> {
    if motion_for_path(bound, scope, brain).is_some_and(MotionVerb::is_position_goal) {
        return None;
    }
    action_for_path_from_depth(bound, scope, brain, 0)
}

fn action_for_path_from_depth<'a>(
    bound: &'a BrainEntityPrograms,
    scope: &mut BrainScope,
    brain: &'a BrainComponent,
    start_depth: usize,
) -> Option<&'a ActionVerb> {
    for depth in (start_depth.min(brain.active_depth())..brain.active_depth()).rev() {
        let (_, activity) = brain.activity_at_depth(depth)?;
        if let Some(action) = activity.action.as_ref()
            && !activity.motion.is_some_and(MotionVerb::is_position_goal)
        {
            return Some(action);
        }
        if let Some(action) = selector_action(bound, scope, brain, depth, activity) {
            return Some(action);
        }
    }
    None
}

pub(super) fn engages_path(
    bound: &BrainEntityPrograms,
    scope: &mut BrainScope,
    brain: &BrainComponent,
) -> bool {
    motion_for_path(bound, scope, brain).is_some_and(is_engaged_motion)
        || action_for_path(bound, scope, brain).is_some()
}

/// Motion that engages the target by itself, with or without an action:
/// pursuit, the two combat-slot verbs and the leap.
fn is_engaged_motion(motion: MotionVerb) -> bool {
    matches!(
        motion,
        MotionVerb::ChaseTarget | MotionVerb::Strafe | MotionVerb::Reposition | MotionVerb::Leap
    )
}

/// Target retention follows the active path's engagement capability, not the
/// verb a selector resolves this tick. An in-range selector may intentionally
/// hold through an actionless committed phase and still need target facts next
/// tick.
///
/// A stance's pose and any activity marked for an attack retain too, wherever
/// they sit: a strike beside a chase, outside any engaging ancestor, keeps its
/// target and committed aim through a co-op re-rank inside the switch margin
/// and a tick out of sight, so its turn holds and it releases. Retention is
/// hysteresis, not a lock: a player nearer by more than the margin still
/// takes the target.
pub(super) fn engages_active(brain: &BrainComponent) -> bool {
    (0..brain.active_depth()).any(|depth| {
        brain.activity_at_depth(depth).is_some_and(|(_, activity)| {
            activity_can_engage(activity) || commits_to_target(activity)
        })
    })
}

/// A stance's rest or hold, or an activity marked for an attack.
fn commits_to_target(activity: &BehaviorActivityDescriptor) -> bool {
    activity.pose.is_some() || activity.attack_turn.is_some()
}

/// Retention cannot depend only on a selector's current row: before fact
/// refresh no current resolution exists, and an in-range hold still needs the
/// target on the next tick. A `move`/`offense` selector that can chase or attack
/// is therefore an engaged activity. Other selector names are not AI consumers.
fn activity_can_engage(activity: &BehaviorActivityDescriptor) -> bool {
    if activity.motion.is_some_and(MotionVerb::is_position_goal) {
        return false;
    }

    activity.motion.is_some_and(is_engaged_motion)
        || activity.action.is_some()
        || activity
            .layers
            .iter()
            .any(|(name, layer)| selector_can_engage(name, layer))
}

fn selector_can_engage(name: &str, layer: &BehaviorLayerDescriptor) -> bool {
    match (name, layer) {
        ("move", BehaviorLayerDescriptor::Selector(entries)) => {
            entries.iter().any(|entry| match entry {
                BehaviorSelectorEntry::Row(row) => row.motion.is_some_and(is_engaged_motion),
                BehaviorSelectorEntry::Motion(motion) => is_engaged_motion(*motion),
            })
        }
        ("offense", BehaviorLayerDescriptor::Selector(entries)) => entries
            .iter()
            .any(|entry| matches!(entry, BehaviorSelectorEntry::Row(row) if row.action.is_some())),
        _ => false,
    }
}

fn selector_motion(
    bound: &BrainEntityPrograms,
    scope: &mut BrainScope,
    brain: &BrainComponent,
    depth: usize,
    activity: &BehaviorActivityDescriptor,
) -> Option<MotionVerb> {
    let (entries, programs) = selector_layer(bound, brain, depth, activity, "move")?;
    let motion_of = |entry: &BehaviorSelectorEntry| match entry {
        BehaviorSelectorEntry::Row(row) => row.motion,
        BehaviorSelectorEntry::Motion(motion) => Some(*motion),
    };
    if let Some(row) = scope.recalled_row(depth, Layer::Move) {
        return row.and_then(|row| entries.get(row)).and_then(motion_of);
    }
    scope.repoint_scope_relative(ScopeRelativeValues {
        time_in_activity_ms: brain.activity_timer(depth).unwrap_or(0.0),
        attacks_fired_in_activity: brain.activity_attack_count(depth).unwrap_or(0),
        attacks_held_in_activity: brain.activity_held_count(depth).unwrap_or(0),
        activity_roll: brain.activity_roll(depth).unwrap_or(0.0),
        damage_in_activity: brain.damage_in_activity(depth).unwrap_or(0.0),
    });
    let chosen = entries
        .iter()
        .zip(programs)
        .position(|(entry, program)| match entry {
            BehaviorSelectorEntry::Row(_) => program
                .as_ref()
                .is_some_and(|program| eval_value(program, scope) == IrValue::Bool(true)),
            BehaviorSelectorEntry::Motion(_) => true,
        });
    scope.record_row(depth, Layer::Move, chosen);
    chosen.and_then(|row| motion_of(&entries[row]))
}

fn selector_action<'a>(
    bound: &'a BrainEntityPrograms,
    scope: &mut BrainScope,
    brain: &'a BrainComponent,
    depth: usize,
    activity: &'a BehaviorActivityDescriptor,
) -> Option<&'a ActionVerb> {
    let (entries, programs) = selector_layer(bound, brain, depth, activity, "offense")?;
    let action_of = |entry: &'a BehaviorSelectorEntry| match entry {
        BehaviorSelectorEntry::Row(row) => row.action.as_ref(),
        BehaviorSelectorEntry::Motion(_) => None,
    };
    if let Some(row) = scope.recalled_row(depth, Layer::Offense) {
        return row
            .and_then(|row| entries.get(row))
            .and_then(action_of)
            .filter(|action| availability::action_available(bound, action));
    }
    scope.repoint_scope_relative(ScopeRelativeValues {
        time_in_activity_ms: brain.activity_timer(depth).unwrap_or(0.0),
        attacks_fired_in_activity: brain.activity_attack_count(depth).unwrap_or(0),
        attacks_held_in_activity: brain.activity_held_count(depth).unwrap_or(0),
        activity_roll: brain.activity_roll(depth).unwrap_or(0.0),
        damage_in_activity: brain.damage_in_activity(depth).unwrap_or(0.0),
    });
    let chosen = entries
        .iter()
        .zip(programs)
        .position(|(entry, program)| match entry {
            // A passing row with no action reads as no match: the search
            // goes on to the next row.
            BehaviorSelectorEntry::Row(row) => {
                row.action
                    .as_ref()
                    .is_some_and(|action| availability::action_available(bound, action))
                    && (row.when.is_none()
                        || program.as_ref().is_some_and(|program| {
                            eval_value(program, scope) == IrValue::Bool(true)
                        }))
            }
            BehaviorSelectorEntry::Motion(_) => false,
        });
    scope.record_row(depth, Layer::Offense, chosen);
    chosen.and_then(|row| action_of(&entries[row]))
}

fn selector_layer<'a>(
    bound: &'a BrainEntityPrograms,
    brain: &BrainComponent,
    depth: usize,
    activity: &'a BehaviorActivityDescriptor,
    name: &str,
) -> Option<SelectorLayer<'a>> {
    let mut envelope_index = 0;
    for prior_depth in 0..depth {
        let active_index = brain.active_activity_index(prior_depth)?;
        let bound_activity = bound
            .envelope(envelope_index)?
            .activities
            .get(active_index)?;
        envelope_index = bound_activity.layers.iter().find_map(|layer| match layer {
            BoundLayer::Graph(index) => Some(*index),
            BoundLayer::Selector(_) => None,
        })?;
    }
    let active_index = brain.active_activity_index(depth)?;
    let bound_activity = bound
        .envelope(envelope_index)?
        .activities
        .get(active_index)?;
    activity
        .layers
        .iter()
        .zip(&bound_activity.layers)
        .find_map(|((layer_name, layer), program)| (layer_name == name).then_some((layer, program)))
        .and_then(|(layer, program)| match (layer, program) {
            (BehaviorLayerDescriptor::Selector(entries), BoundLayer::Selector(programs)) => {
                Some((entries.as_slice(), programs.as_slice()))
            }
            _ => None,
        })
}

/// Resolve the one mesh animation state driven by the active path. A nested
/// phase's clip wins even when that phase has no action (windup/recover), then
/// the active composite supplies locomotion, and a root leaf supplies the
/// degenerate one-level fallback. A locomotion state yields to the rest clip
/// at a standstill: a root leaf that pursues without acting, and a nested
/// leaf that only replays its moving ancestor's travel cycle (see
/// [`replays_ancestor_travel`]).
pub(super) fn animation_for_path(brain: &BrainComponent, moving: bool) -> Option<&str> {
    if brain.active_depth() > 1 {
        let leaf_depth = brain.active_depth() - 1;
        let (_, leaf) = brain.activity_at_depth(leaf_depth)?;
        if leaf.animation.is_some() {
            if !moving && replays_ancestor_travel(brain, leaf_depth, leaf) {
                return rest_animation(&brain.graph);
            }
            return leaf.animation.as_deref();
        }
    }
    for depth in (0..brain.active_depth()).rev() {
        let (_, activity) = brain.activity_at_depth(depth)?;
        if !activity.layers.is_empty() && activity.animation.is_some() {
            return activity.animation.as_deref();
        }
    }
    let (_, leaf) = brain.activity_at_depth(brain.active_depth().checked_sub(1)?)?;
    if !moving && is_locomotion_activity(leaf) {
        return rest_animation(&brain.graph);
    }
    leaf.animation.as_deref()
}

/// Whether a nested leaf is locomotion by inheritance: it declares no motion,
/// action, layer, pose or attack mark of its own, and plays the same clip as
/// the nearest ancestor that supplies its motion, when that ancestor pursues
/// or travels (its own locomotion motion, or a `move` selector that can
/// engage). Such a leaf is that ancestor's travel cycle under another name,
/// so it rests at a standstill as the ancestor would. A leaf with a clip of
/// its own (a hand-written windup or recover) is a phase, and keeps it.
fn replays_ancestor_travel(
    brain: &BrainComponent,
    leaf_depth: usize,
    leaf: &BehaviorActivityDescriptor,
) -> bool {
    if leaf.motion.is_some()
        || leaf.action.is_some()
        || !leaf.layers.is_empty()
        || commits_to_target(leaf)
    {
        return false;
    }
    let Some(supplier) = (0..leaf_depth).rev().find_map(|depth| {
        let (_, activity) = brain.activity_at_depth(depth)?;
        (activity.motion.is_some() || activity.layers.contains_key("move")).then_some(activity)
    }) else {
        return false;
    };
    let travels = is_locomotion_activity(supplier)
        || supplier
            .layers
            .get("move")
            .is_some_and(|layer| selector_can_engage("move", layer));
    travels && supplier.animation.is_some() && supplier.animation == leaf.animation
}

pub(super) fn steering_for(motion: MotionVerb) -> SteeringIntent {
    match motion {
        MotionVerb::ChaseTarget => SteeringIntent::Chase,
        MotionVerb::MoveToAnchor
        | MotionVerb::MoveToLastKnown
        | MotionVerb::Patrol
        | MotionVerb::Hold => SteeringIntent::Clear,
        MotionVerb::Freeze => SteeringIntent::Hold,
        // Their goal is a slot the combat-slot batch claims, after compute:
        // `engaged_motion::settle` replaces this with `MoveTo` that slot, or
        // leaves it standing when none is claimed.
        MotionVerb::Strafe | MotionVerb::Reposition => SteeringIntent::Clear,
        // Its goal is the spot it fixes on entry: `leap::steer` replaces this
        // with `MoveTo` that spot.
        MotionVerb::Leap => SteeringIntent::Clear,
    }
}

#[cfg(test)]
mod statechart_tests {
    use std::collections::{BTreeMap, HashSet};
    use std::sync::Arc;

    use postretro_entities::components::brain::BrainComponent;
    use postretro_foundation::{
        ActionVerb, AttackParams, BRAIN_ACTIVITY_ROLL_INPUT, BRAIN_DAMAGE_IN_ACTIVITY_INPUT,
        BRAIN_TIME_IN_ACTIVITY_MS_INPUT, BehaviorDrawSalt, BehaviorGraphEnvelope,
        BehaviorSelectorRow, GuardedRow, IrNode, IrValue, behavior_draw_seed,
    };

    use super::*;
    use crate::alloc_probe::AllocSnapshot;
    use crate::brain_programs::bind_graph;
    use crate::candidate_scope::CandidateScope;

    fn activity(
        animation: &str,
        motion: Option<MotionVerb>,
        action: Option<ActionVerb>,
        layers: BTreeMap<String, BehaviorLayerDescriptor>,
    ) -> BehaviorActivityDescriptor {
        BehaviorActivityDescriptor {
            pose: None,
            stagger_to: None,
            passes: None,
            sound: None,
            animation: Some(animation.to_string()),
            motion,
            action,
            on_enter: None,
            facing: None,
            reposition: None,
            attack_turn: None,
            speed: None,
            layers,
        }
    }

    fn constant(value: bool) -> IrNode {
        IrNode::Const {
            value: IrValue::Bool(value),
        }
    }

    fn elapsed_at_least(milliseconds: f32) -> IrNode {
        IrNode::Ge {
            a: Box::new(IrNode::Input {
                name: BRAIN_TIME_IN_ACTIVITY_MS_INPUT.to_string(),
                owner: None,
            }),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(milliseconds),
            }),
        }
    }

    fn nested_fixture(outer_escape: bool) -> BehaviorGraphDescriptor {
        let offense = BehaviorGraphEnvelope {
            rest_exits: Default::default(),
            initial: "windup".to_string(),
            activities: BTreeMap::from([
                (
                    "windup".to_string(),
                    activity("windup", None, None, BTreeMap::new()),
                ),
                (
                    "commit".to_string(),
                    activity(
                        "commit",
                        None,
                        Some(ActionVerb::Attack {
                            name: "slam".to_string(),
                            at: None,
                            at_default: false,
                        }),
                        BTreeMap::new(),
                    ),
                ),
                (
                    "recover".to_string(),
                    activity("recover", None, None, BTreeMap::new()),
                ),
            ]),
            transitions: BTreeMap::from([
                (
                    "windup".to_string(),
                    vec![GuardedRow {
                        release_after: None,
                        queue: None,
                        after_moment: false,
                        to: "commit".to_string(),
                        when: elapsed_at_least(10.0),
                    }],
                ),
                (
                    "commit".to_string(),
                    vec![GuardedRow {
                        release_after: None,
                        queue: None,
                        after_moment: false,
                        to: "recover".to_string(),
                        when: elapsed_at_least(10.0),
                    }],
                ),
            ]),
        };
        let move_selector = BehaviorLayerDescriptor::Selector(vec![
            BehaviorSelectorEntry::Row(BehaviorSelectorRow {
                when: Some(IrNode::Not {
                    x: Box::new(constant(false)),
                }),
                motion: Some(MotionVerb::ChaseTarget),
                action: None,
            }),
            BehaviorSelectorEntry::Motion(MotionVerb::Hold),
        ]);
        BehaviorGraphDescriptor {
            ai: Default::default(),
            knockback: Default::default(),
            envelope: BehaviorGraphEnvelope {
                rest_exits: Default::default(),
                initial: "engage".to_string(),
                activities: BTreeMap::from([
                    (
                        "engage".to_string(),
                        activity(
                            "locomotion",
                            None,
                            None,
                            BTreeMap::from([
                                ("move".to_string(), move_selector),
                                (
                                    "offense".to_string(),
                                    BehaviorLayerDescriptor::Graph(offense),
                                ),
                            ]),
                        ),
                    ),
                    (
                        "rest".to_string(),
                        activity("idle", Some(MotionVerb::Hold), None, BTreeMap::new()),
                    ),
                ]),
                transitions: if outer_escape {
                    BTreeMap::from([(
                        "*".to_string(),
                        vec![GuardedRow {
                            release_after: None,
                            queue: None,
                            after_moment: false,
                            to: "rest".to_string(),
                            when: constant(true),
                        }],
                    )])
                } else {
                    Default::default()
                },
            },
            candidate_filter: None,
            retaliation: None,
            patrol: None,
            attacks: BTreeMap::from([(
                "slam".to_string(),
                AttackParams {
                    sound: None,
                    weapon: None,
                    damage: Some(8.0),
                    max_range: Some(2.0),
                    cooldown_ms: Some(100.0),
                    engagement_radius: None,
                    standoff_distance: None,
                    queue_range: None,
                    damage_type: None,
                    draws: None,
                    mode: None,
                },
            )]),
            engagement_radius: None,
            move_speed: 3.5,
        }
    }

    /// Exercise the production descriptor parser before binding the synthetic
    /// statechart. The direct `outer_escape` variant above remains useful for
    /// the one focused ordering branch below; this parsed fixture carries the
    /// complete windup → commit → recover path used by the end-to-end checks.
    fn parsed_nested_fixture() -> BehaviorGraphDescriptor {
        // The attack is a handle as `defineAttack` builds it; this raw VM has
        // no SDK.
        const SOURCE: &str = r#"const slam = { kind: "attack", name: "slam", damage: 8, maxRange: 2, cooldownMs: 100 };
        ({ components: { behavior: {
            initial: "engage",
            moveSpeed: 3.5,
            activities: {
                engage: {
                    animation: "locomotion",
                    layers: {
                        move: [
                            { when: { op: "not", x: { op: "const", value: false } }, motion: "chaseTarget" },
                            "hold"
                        ],
                        offense: {
                            initial: "windup",
                            activities: {
                                windup: { animation: "windup" },
                                commit: { animation: "commit", action: { attack: slam } },
                                recover: { animation: "recover" }
                            },
                            transitions: {
                                windup: [{ when: { op: "ge", a: { op: "input", name: "@brain.timeInActivityMs" }, b: { op: "const", value: 10 } }, to: "commit" }],
                                commit: [{ when: { op: "ge", a: { op: "input", name: "@brain.timeInActivityMs" }, b: { op: "const", value: 10 } }, to: "recover" }]
                            }
                        }
                    }
                },
                rest: { animation: "idle", motion: "hold" }
            },
            transitions: {}
        } } })"#;

        let runtime = rquickjs::Runtime::new().expect("synthetic JS runtime");
        let context = rquickjs::Context::full(&runtime).expect("synthetic JS context");
        context.with(|ctx| {
            let value = ctx
                .eval(SOURCE)
                .expect("synthetic nested behavior source evaluates");
            postretro_scripting_core::data_descriptors::entity_descriptor_from_js(&ctx, value)
                .expect("synthetic nested behavior parses")
                .behavior
                .expect("synthetic entity carries a behavior graph")
        })
    }

    fn bound(graph: &BehaviorGraphDescriptor) -> (BrainEntityPrograms, BrainScope) {
        let scope = BrainScope::for_validation();
        let candidate_scope = CandidateScope::for_validation();
        let programs = bind_graph(
            &scope,
            &candidate_scope,
            Arc::new(graph.clone()),
            None,
            &[],
            0,
            &postretro_foundation::attack_budget::AttackBudgetVocabulary::default(),
            &mut HashSet::new(),
        );
        (programs, scope)
    }

    #[test]
    fn parsed_nested_fixture_covers_entry_timers_order_selectors_and_animation_without_tick_allocations()
     {
        let graph = parsed_nested_fixture();
        let (programs, mut scope) = bound(&graph);
        let mut brain = BrainComponent::from_graph(&graph);

        assert_eq!(
            brain.active_path_names(),
            ["engage", "windup"],
            "AC7: initial composite entry fully descends"
        );
        assert_eq!(
            brain.activity_timer(0),
            Some(0.0),
            "AC9: parent timer resets before entry work"
        );
        assert_eq!(
            brain.activity_timer(1),
            Some(0.0),
            "AC9: descendant timer resets before entry work"
        );
        assert_eq!(
            animation_for_path(&brain, true),
            Some("windup"),
            "AC12: a non-action offense windup drives the replicated animation"
        );
        assert_eq!(
            brain.take_entry_pending(),
            Some(0),
            "AC7: initial descent has one entry edge"
        );
        assert_eq!(
            motion_for_path(&programs, &mut scope, &brain),
            Some(MotionVerb::ChaseTarget),
            "AC17: move selector evaluates `not` and wins before fallback"
        );

        let snapshot = AllocSnapshot::arm();
        assert!(
            !select_transition_path(&programs, &mut scope, &mut brain),
            "AC7: windup holds before its elapsed-time window"
        );
        assert_eq!(
            snapshot.allocs_since(),
            0,
            "AC13: nested transition evaluation allocates nothing"
        );

        brain.time_in_activity_ms[0] = 20.0;
        brain.time_in_activity_ms[1] = 10.0;
        let snapshot = AllocSnapshot::arm();
        assert!(
            select_transition_path(&programs, &mut scope, &mut brain),
            "AC8: child guard sees its own elapsed timer"
        );
        assert_eq!(
            snapshot.allocs_since(),
            0,
            "AC13: per-level timer re-pointing allocates nothing"
        );
        assert_eq!(
            brain.active_path_names(),
            ["engage", "commit"],
            "AC7: one transition seats commit, not recover, this tick"
        );
        assert_eq!(
            brain.activity_timer(0),
            Some(20.0),
            "AC8: parent timer survives inner transition"
        );
        assert_eq!(
            brain.activity_timer(1),
            Some(0.0),
            "AC9: entered child timer resets atomically"
        );
        assert_eq!(
            brain.take_entry_pending(),
            Some(1),
            "AC7: commit produces exactly one attack-entry edge"
        );
        assert_eq!(
            action_for_path(&programs, &mut scope, &brain),
            Some(&ActionVerb::Attack {
                name: "slam".to_string(),
                at: None,
                at_default: false
            }),
            "AC7/AC17: the active offense leaf supplies the one edge-fired action"
        );
        let snapshot = AllocSnapshot::arm();
        assert_eq!(
            animation_for_path(&brain, true),
            Some("commit"),
            "AC12: offense leaf collapses to one animation name"
        );
        assert_eq!(
            snapshot.allocs_since(),
            0,
            "AC13: animation collapse borrows the graph without allocating"
        );

        assert!(
            !select_transition_path(&programs, &mut scope, &mut brain),
            "AC7: an entered phase is first evaluated on the following call and holds at zero"
        );
        brain.time_in_activity_ms[1] = 10.0;
        assert!(select_transition_path(&programs, &mut scope, &mut brain));
        assert_eq!(
            brain.active_path_names(),
            ["engage", "recover"],
            "AC7: commit exits only after its own window"
        );
        assert_eq!(
            animation_for_path(&brain, true),
            Some("recover"),
            "AC12: a non-action offense recovery drives the replicated animation"
        );

        let escape_graph = nested_fixture(true);
        let (escape_programs, mut escape_scope) = bound(&escape_graph);
        let mut escaping = BrainComponent::from_graph(&escape_graph);
        assert!(select_transition_path(
            &escape_programs,
            &mut escape_scope,
            &mut escaping
        ));
        assert_eq!(
            escaping.active_path_names(),
            ["rest"],
            "AC10: outer wildcard preempts the inner phase"
        );
    }

    #[test]
    fn arbitrary_selector_layers_are_not_ai_motion_or_action_consumers() {
        let custom = activity(
            "idle",
            None,
            None,
            BTreeMap::from([(
                "presentation".to_string(),
                BehaviorLayerDescriptor::Selector(vec![BehaviorSelectorEntry::Row(
                    BehaviorSelectorRow {
                        when: None,
                        motion: Some(MotionVerb::ChaseTarget),
                        action: Some(ActionVerb::Attack {
                            name: "slam".to_string(),
                            at: None,
                            at_default: false,
                        }),
                    },
                )]),
            )]),
        );

        assert!(
            !activity_can_engage(&custom),
            "only selectors named move/offense feed AI engagement semantics"
        );
    }

    fn roll_input() -> Box<IrNode> {
        Box::new(IrNode::Input {
            name: BRAIN_ACTIVITY_ROLL_INPUT.to_string(),
            owner: None,
        })
    }

    fn half() -> Box<IrNode> {
        Box::new(IrNode::Const {
            value: IrValue::Number(0.5),
        })
    }

    fn roll_below_half() -> IrNode {
        IrNode::Lt {
            a: roll_input(),
            b: half(),
        }
    }

    fn roll_at_least_half() -> IrNode {
        IrNode::Ge {
            a: roll_input(),
            b: half(),
        }
    }

    fn and(a: IrNode, b: IrNode) -> IrNode {
        IrNode::And {
            a: Box::new(a),
            b: Box::new(b),
        }
    }

    fn row(to: &str, when: IrNode) -> GuardedRow {
        GuardedRow {
            release_after: None,
            queue: None,
            after_moment: false,
            to: to.to_string(),
            when,
        }
    }

    fn flat_graph(
        activities: &[&str],
        transitions: BTreeMap<String, Vec<GuardedRow>>,
    ) -> BehaviorGraphDescriptor {
        BehaviorGraphDescriptor {
            ai: Default::default(),
            knockback: Default::default(),
            envelope: BehaviorGraphEnvelope {
                rest_exits: Default::default(),
                initial: activities[0].to_string(),
                activities: activities
                    .iter()
                    .map(|name| {
                        (
                            name.to_string(),
                            activity(name, Some(MotionVerb::Hold), None, BTreeMap::new()),
                        )
                    })
                    .collect(),
                transitions,
            },
            candidate_filter: None,
            retaliation: None,
            patrol: None,
            attacks: BTreeMap::new(),
            engagement_radius: None,
            move_speed: 3.5,
        }
    }

    fn seeded(graph: &BehaviorGraphDescriptor, placement: u32) -> BrainComponent {
        let mut brain = BrainComponent::from_graph(graph);
        brain.seed_behavior_draws(behavior_draw_seed(
            "roller",
            BehaviorDrawSalt::Placement(placement),
        ));
        brain
    }

    // R3 (P3) and R6: one entry holds one roll that every row at its level
    // reads; each re-entry draws again.
    #[test]
    fn activity_roll_is_fixed_for_one_entry_shared_by_its_rows_and_redrawn_on_reentry() {
        // `decide` branches on the roll once its dwell passes. A trailing
        // always-true row catches branch rows that disagree about the roll: if
        // they read different values, neither may pass.
        let graph = flat_graph(
            &["decide", "high", "low", "stuck"],
            BTreeMap::from([
                (
                    "decide".to_string(),
                    vec![
                        row("low", and(roll_below_half(), elapsed_at_least(10.0))),
                        row("high", and(roll_at_least_half(), elapsed_at_least(10.0))),
                        row("stuck", elapsed_at_least(10.0)),
                    ],
                ),
                (
                    "low".to_string(),
                    vec![row("decide", elapsed_at_least(10.0))],
                ),
                (
                    "high".to_string(),
                    vec![row("decide", elapsed_at_least(10.0))],
                ),
            ]),
        );
        let (programs, mut scope) = bound(&graph);
        let mut brain = seeded(&graph, 1);

        let mut entry_rolls = Vec::new();
        for _ in 0..200 {
            assert_eq!(brain.active_path_names(), ["decide"]);
            let roll = brain.activity_roll(0).expect("decide is active");
            assert!((0.0..1.0).contains(&roll), "roll {roll} lies in [0, 1)");
            entry_rolls.push(roll);

            // Fixed for the entry: evaluating while it holds never redraws.
            for _ in 0..3 {
                assert!(!select_transition_path(&programs, &mut scope, &mut brain));
                brain.tick_activity_timers(2.0);
                assert_eq!(brain.activity_roll(0), Some(roll), "fixed until left");
            }

            brain.tick_activity_timers(10.0);
            assert!(select_transition_path(&programs, &mut scope, &mut brain));
            let expected = if roll < 0.5 { "low" } else { "high" };
            assert_eq!(
                brain.active_path_names(),
                [expected],
                "both branch rows read this entry's roll {roll}"
            );

            brain.tick_activity_timers(10.0);
            assert!(select_transition_path(&programs, &mut scope, &mut brain));
        }

        let mut distinct = entry_rolls.clone();
        distinct.sort_by(f32::total_cmp);
        distinct.dedup();
        assert!(
            distinct.len() > 190,
            "re-entry draws again: {} distinct rolls over 200 entries",
            distinct.len()
        );
        assert!(entry_rolls.iter().any(|roll| *roll < 0.5));
        assert!(entry_rolls.iter().any(|roll| *roll >= 0.5));
    }

    // S5: a row authored without `when` is always enabled: it passes on the
    // first evaluation, and an earlier guarded row still outranks it.
    #[test]
    fn a_row_without_when_is_always_enabled() {
        let graph: BehaviorGraphDescriptor = serde_json::from_value(serde_json::json!({
            "initial": "idle",
            "moveSpeed": 3.5,
            "activities": {
                "idle": { "animation": "idle", "motion": "hold" },
                "early": { "animation": "early", "motion": "hold" },
                "walk": { "animation": "walk", "motion": "hold" }
            },
            "transitions": {
                "idle": [
                    { "to": "early", "when": { "op": "ge", "a": { "op": "input", "name": "@brain.timeInActivityMs" }, "b": { "op": "const", "value": 1000 } } },
                    { "to": "walk" }
                ],
                "walk": [{ "to": "idle" }]
            }
        }))
        .expect("rows without `when` deserialize");
        let (programs, mut scope) = bound(&graph);
        let mut brain = seeded(&graph, 0);

        assert!(select_transition_path(&programs, &mut scope, &mut brain));
        assert_eq!(
            brain.active_path_names(),
            ["walk"],
            "the unguarded row passes"
        );
        assert!(select_transition_path(&programs, &mut scope, &mut brain));
        assert_eq!(brain.active_path_names(), ["idle"]);

        brain.tick_activity_timers(1000.0);
        assert!(select_transition_path(&programs, &mut scope, &mut brain));
        assert_eq!(
            brain.active_path_names(),
            ["early"],
            "an earlier guarded row that passes still wins"
        );
    }

    // R3 (P3): a graph reseat seats `decide` and its own row leaves it in the
    // same pass, so the rows read the roll the reseat drew, not the one the
    // replaced activity held.
    #[test]
    fn an_activity_reseated_and_left_on_one_tick_reads_its_own_fresh_roll() {
        let graph = flat_graph(
            &["decide", "high", "low"],
            BTreeMap::from([(
                "decide".to_string(),
                vec![
                    row("low", roll_below_half()),
                    row("high", roll_at_least_half()),
                ],
            )]),
        );
        let (programs, mut scope) = bound(&graph);
        let mut discriminating = 0;
        for placement in 0..64 {
            let mut brain = seeded(&graph, placement);
            assert!(select_transition_path(&programs, &mut scope, &mut brain));
            for _ in 0..8 {
                let stale = brain.activity_roll(0).expect("a branch is active");
                // The AI pass reseats, then evaluates, on one tick.
                assert!(brain.reseat_to_initial());
                let fresh = brain.activity_roll(0).expect("decide is reseated");
                assert!(select_transition_path(&programs, &mut scope, &mut brain));
                let expected = if fresh < 0.5 { "low" } else { "high" };
                assert_eq!(brain.active_path_names(), [expected]);
                if (stale < 0.5) != (fresh < 0.5) {
                    discriminating += 1;
                }
            }
        }
        assert!(
            discriminating > 0,
            "some reseat must replace a roll on the other side of 0.5"
        );
    }

    // R4 (P4): levels seated by one descent draw independent rolls, and a
    // nested transition redraws and zeroes only the nested level.
    #[test]
    fn nested_levels_draw_independent_rolls_and_a_nested_transition_redraws_only_its_level() {
        let graph = nested_fixture(false);
        let (programs, mut scope) = bound(&graph);
        let mut opposite_sides = [false; 2];
        for placement in 0..64 {
            let mut brain = seeded(&graph, placement);
            assert_eq!(brain.active_path_names(), ["engage", "windup"]);
            let outer = brain.activity_roll(0).expect("engage is seated");
            let inner = brain.activity_roll(1).expect("windup is seated");
            assert_ne!(outer, inner, "one descent draws one roll per level");
            if (outer < 0.5) != (inner < 0.5) {
                opposite_sides[usize::from(outer < 0.5)] = true;
            }

            brain.tick_activity_timers(20.0);
            assert!(select_transition_path(&programs, &mut scope, &mut brain));
            assert_eq!(brain.active_path_names(), ["engage", "commit"]);
            assert_eq!(
                brain.activity_roll(0),
                Some(outer),
                "the parent keeps its roll"
            );
            assert_eq!(brain.activity_timer(0), Some(20.0), "and its timer");
            assert_eq!(
                brain.activity_timer(1),
                Some(0.0),
                "the entered level zeroes"
            );
            let redrawn = brain.activity_roll(1).expect("commit is seated");
            assert_ne!(redrawn, inner, "the entered level draws again");
        }
        assert_eq!(
            opposite_sides,
            [true, true],
            "the levels' rolls are uncorrelated: each falls either side of the other"
        );
    }

    // R5 (P5): move and offense selectors read their own level's roll, not the
    // roll of the level the transition pass evaluated last.
    #[test]
    fn selector_guards_read_their_own_levels_roll() {
        let inner = BehaviorGraphEnvelope {
            rest_exits: Default::default(),
            initial: "idle".to_string(),
            activities: BTreeMap::from([(
                "idle".to_string(),
                activity("idle", None, None, BTreeMap::new()),
            )]),
            transitions: BTreeMap::new(),
        };
        let layers = BTreeMap::from([
            (
                "move".to_string(),
                BehaviorLayerDescriptor::Selector(vec![
                    BehaviorSelectorEntry::Row(BehaviorSelectorRow {
                        when: Some(roll_below_half()),
                        motion: Some(MotionVerb::ChaseTarget),
                        action: None,
                    }),
                    BehaviorSelectorEntry::Motion(MotionVerb::Hold),
                ]),
            ),
            (
                "offense".to_string(),
                BehaviorLayerDescriptor::Selector(vec![BehaviorSelectorEntry::Row(
                    BehaviorSelectorRow {
                        when: Some(roll_below_half()),
                        motion: None,
                        action: Some(ActionVerb::Attack {
                            name: "slam".to_string(),
                            at: None,
                            at_default: false,
                        }),
                    },
                )]),
            ),
            ("inner".to_string(), BehaviorLayerDescriptor::Graph(inner)),
        ]);
        let mut graph = nested_fixture(false);
        graph.envelope = BehaviorGraphEnvelope {
            rest_exits: Default::default(),
            initial: "engage".to_string(),
            activities: BTreeMap::from([(
                "engage".to_string(),
                activity("locomotion", None, None, layers),
            )]),
            transitions: BTreeMap::new(),
        };
        let (programs, mut scope) = bound(&graph);

        let mut discriminating = 0;
        for placement in 0..64 {
            let mut brain = seeded(&graph, placement);
            assert_eq!(brain.active_path_names(), ["engage", "idle"]);
            let outer = brain.activity_roll(0).expect("engage is seated");
            let inner = brain.activity_roll(1).expect("idle is seated");
            // The transition pass leaves the scope pointing at the inner level.
            assert!(!select_transition_path(&programs, &mut scope, &mut brain));

            let expected_motion = if outer < 0.5 {
                MotionVerb::ChaseTarget
            } else {
                MotionVerb::Hold
            };
            assert_eq!(
                motion_for_path(&programs, &mut scope, &brain),
                Some(expected_motion),
                "the move selector reads engage's roll {outer}"
            );
            assert_eq!(
                action_for_path(&programs, &mut scope, &brain).is_some(),
                outer < 0.5,
                "the offense selector reads engage's roll {outer}"
            );
            if (outer < 0.5) != (inner < 0.5) {
                discriminating += 1;
            }
        }
        assert!(
            discriminating > 0,
            "some seed must put the two levels' rolls on opposite sides of 0.5"
        );
    }
    fn damage_at_least(points: f32) -> IrNode {
        IrNode::Ge {
            a: Box::new(IrNode::Input {
                name: BRAIN_DAMAGE_IN_ACTIVITY_INPUT.to_string(),
                owner: None,
            }),
            b: Box::new(IrNode::Const {
                value: IrValue::Number(points),
            }),
        }
    }

    // Scope-relative damage: a nested entry zeroes only the entered level's
    // sum, and the outer level keeps counting across it.
    #[test]
    fn a_nested_entry_zeroes_only_its_levels_damage_sum_and_the_outer_level_keeps_counting() {
        let graph = nested_fixture(false);
        let (programs, mut scope) = bound(&graph);
        let mut brain = BrainComponent::from_graph(&graph);
        assert_eq!(brain.active_path_names(), ["engage", "windup"]);

        brain.record_damage_in_activity(12.0);
        assert_eq!(brain.damage_in_activity(0), Some(12.0));
        assert_eq!(brain.damage_in_activity(1), Some(12.0));

        brain.tick_activity_timers(20.0);
        assert!(select_transition_path(&programs, &mut scope, &mut brain));
        assert_eq!(brain.active_path_names(), ["engage", "commit"]);
        assert_eq!(
            brain.damage_in_activity(0),
            Some(12.0),
            "engage keeps its sum"
        );
        assert_eq!(brain.damage_in_activity(1), Some(0.0), "commit starts at 0");

        brain.record_damage_in_activity(5.0);
        assert_eq!(brain.damage_in_activity(0), Some(17.0));
        assert_eq!(brain.damage_in_activity(1), Some(5.0));
    }

    // A row reads its own level's sum: chip damage below the threshold holds,
    // and the hit that reaches it passes the row on the next evaluation.
    #[test]
    fn a_damage_row_passes_at_its_threshold_and_never_below_it() {
        let graph = flat_graph(
            &["hold", "flinch"],
            BTreeMap::from([(
                "hold".to_string(),
                vec![row("flinch", damage_at_least(25.0))],
            )]),
        );
        let (programs, mut scope) = bound(&graph);
        let mut brain = BrainComponent::from_graph(&graph);

        brain.record_damage_in_activity(20.0);
        assert!(!select_transition_path(&programs, &mut scope, &mut brain));
        assert_eq!(brain.active_path_names(), ["hold"]);

        brain.record_damage_in_activity(5.0);
        assert!(select_transition_path(&programs, &mut scope, &mut brain));
        assert_eq!(brain.active_path_names(), ["flinch"]);
        assert_eq!(brain.damage_in_activity(0), Some(0.0));
    }

    /// The nested fixture resting in `rest`, its offense windup playing
    /// `windup` clip, seated in `engage` → `windup`.
    fn seated_windup(windup: &str) -> BrainComponent {
        let mut graph = nested_fixture(false);
        graph.envelope.initial = "rest".to_string();
        let BehaviorLayerDescriptor::Graph(offense) = graph
            .envelope
            .activities
            .get_mut("engage")
            .unwrap()
            .layers
            .get_mut("offense")
            .unwrap()
        else {
            panic!("the offense is a graph");
        };
        offense.activities.get_mut("windup").unwrap().animation = Some(windup.to_string());
        let engage = graph
            .envelope
            .activities
            .keys()
            .position(|name| name == "engage")
            .unwrap();
        let mut brain = BrainComponent::from_graph(&graph);
        assert!(brain.enter_activity_at(0, engage));
        assert_eq!(brain.active_path_names(), ["engage", "windup"]);
        brain
    }

    // A nested actionless leaf that replays its chasing ancestor's travel
    // cycle is locomotion: stopped, it plays the rest clip, not a run in place.
    #[test]
    fn a_stopped_nested_leaf_replaying_its_ancestors_travel_cycle_plays_rest() {
        let brain = seated_windup("locomotion");
        assert_eq!(animation_for_path(&brain, false), Some("idle"));
        assert_eq!(animation_for_path(&brain, true), Some("locomotion"));
    }

    // A nested leaf with a clip of its own is a phase: it plays still.
    #[test]
    fn a_stopped_nested_phase_with_its_own_clip_keeps_it() {
        let brain = seated_windup("windup");
        assert_eq!(animation_for_path(&brain, false), Some("windup"));
        assert_eq!(animation_for_path(&brain, true), Some("windup"));
    }
}
