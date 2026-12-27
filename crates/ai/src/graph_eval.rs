// Recursive behavior-statechart evaluation and the verb resolvers used by the
// AI tick. The transition ordering contract lives entirely in
// `select_transitions`.

use postretro_entities::components::brain::{BrainComponent, TravelVariant};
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
#[cfg(test)]
mod statechart_tests;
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

/// The `facing` the active path declares: that of the deepest active activity
/// to author one. An activity's `facing` covers the motion its own selector
/// layer supplies, and any deeper activity that names none.
///
/// A staggered activity that authors none declares `travel`, which holds the
/// heading of a body that stands still. One authored around it does not reach
/// in.
pub(super) fn declared_facing(brain: &BrainComponent) -> Option<FacingPolicy> {
    let stagger = brain.stagger_depth();
    (stagger.unwrap_or(0)..brain.active_depth())
        .rev()
        .find_map(|depth| brain.activity_at_depth(depth)?.1.facing)
        .or_else(|| stagger.map(|_| FacingPolicy::Travel))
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

/// The action the enemy takes: what it fires, stands off for and engages by.
/// While it is staggered, an action offered around the staggered activity is
/// not taken.
pub(super) fn action_for_path<'a>(
    bound: &'a BrainEntityPrograms,
    scope: &mut BrainScope,
    brain: &'a BrainComponent,
) -> Option<&'a ActionVerb> {
    action_from_depth(bound, scope, brain, brain.stagger_depth().unwrap_or(0))
}

/// The action the path offers, whether or not a stagger keeps the enemy from
/// taking it. Guards read its cooldown, so a row around a staggered activity
/// reads what it would read around any other.
pub(super) fn offered_action<'a>(
    bound: &'a BrainEntityPrograms,
    scope: &mut BrainScope,
    brain: &'a BrainComponent,
) -> Option<&'a ActionVerb> {
    action_from_depth(bound, scope, brain, 0)
}

/// The deepest action offered at or below `start_depth`. A path whose motion is
/// a position goal offers none.
fn action_from_depth<'a>(
    bound: &'a BrainEntityPrograms,
    scope: &mut BrainScope,
    brain: &'a BrainComponent,
    start_depth: usize,
) -> Option<&'a ActionVerb> {
    if motion_for_path(bound, scope, brain).is_some_and(MotionVerb::is_position_goal) {
        return None;
    }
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
/// and a tick out of sight. Retention is hysteresis, not a lock: a player
/// nearer by more than the margin still takes the target. What locks it, from
/// an attack's tell to its end, is `kept_target`.
pub(super) fn engages_active(brain: &BrainComponent) -> bool {
    (0..brain.active_depth()).any(|depth| {
        brain.activity_at_depth(depth).is_some_and(|(_, activity)| {
            activity_can_engage(activity) || commits_to_target(activity)
        })
    })
}

/// Whether the active path keeps an acquired target from tick to tick: one that
/// engages it, or a staggered one, whatever it does. A target that ducks behind
/// cover would otherwise end a knockdown through its lost-target row.
pub(super) fn retains_target(brain: &BrainComponent) -> bool {
    brain.is_staggered() || engages_active(brain)
}

/// [`retains_target`] once this tick's motion has resolved: an enemy on its way
/// to a position goal lets its target go, unless it is staggered.
pub(super) fn keeps_target(brain: &BrainComponent, motion: Option<MotionVerb>) -> bool {
    brain.is_staggered()
        || (!motion.is_some_and(MotionVerb::is_position_goal) && engages_active(brain))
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

/// The animation behind the state the clip clock tracks: the path's own, whose
/// travel variants share it, or the drawn state itself at a locomotion rest.
pub(crate) fn drawn_animation(brain: &BrainComponent) -> Option<&str> {
    let drawn = brain.clip_clock.state.as_deref()?;
    let base = animation_for_path(brain, true)
        .filter(|base| TravelVariant::of_state(base, drawn).is_some());
    Some(base.unwrap_or(drawn))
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
