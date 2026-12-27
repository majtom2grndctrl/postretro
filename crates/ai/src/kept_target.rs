// Whether an NPC is mid-attack, and on whom. This module alone answers it:
// target selection keeps the target it names, against a nearer one and against
// one that hurts the NPC; attack turns keep a begun release's turn by it; and
// the graph step ranks targets again where one attack runs into the next.
// See: context/lib/entity_model.md §7c

use glam::Vec3;
use postretro_entities::EntityRegistry;
use postretro_entities::components::brain::{
    AttackUnderway, BrainComponent, PathAttack, SeatedPath,
};
use postretro_foundation::{
    ActionVerb, BehaviorActivityDescriptor, BehaviorLayerDescriptor, BehaviorSelectorEntry,
    MotionVerb,
};

use crate::attack_turns::{attack_index, path_mark};
use crate::clip_clock;
use crate::targeting::{TargetPawn, target_candidate};

/// Settle what the NPC is in as its run begins, before it drops or selects a
/// target. `live`: a burst or a swing's window still runs.
///
/// An attack begins when its turn is granted, be it at a stance's rest, whose
/// row opens on the grant, or under a mark. One that takes no turn first
/// begins as it fires. It lasts while its release or recover is active and
/// while anything it started is live, with or without its turn. A tell without
/// one is waiting, not attacking.
pub(crate) fn begin_run(brain: &mut BrainComponent, live: bool) {
    let before = brain.attack_turns.underway.take();
    if !brain.acts() {
        return;
    }
    let path = path_attack(brain, before.and_then(|underway| underway.path));
    if !live && path.is_none() && !holds_queued_grant(brain) {
        return;
    }
    let target = before
        .map(|underway| (underway.target, underway.target_life))
        .or_else(|| Some((brain.acquired_target?, brain.acquired_target_life)))
        .or_else(|| {
            let turn = brain.attack_turns.held().next()?;
            Some((turn.target, turn.target_life))
        });
    // An attack begun on nobody may still take a target.
    brain.attack_turns.underway = target.map(|(target, target_life)| AttackUnderway {
        target,
        target_life,
        path,
    });
}

/// Follow the rows this run took. `true` when the path left an attack with
/// nothing of it live and may at once attack again: that attack is the next
/// one, and targets are ranked before it.
pub(crate) fn next_attack_begins(brain: &mut BrainComponent, live: bool) -> bool {
    let Some(underway) = brain.attack_turns.underway else {
        return false;
    };
    let Some(left) = underway.path else {
        return false;
    };
    let path = path_attack(brain, Some(left))
        .filter(|path| path.attack == left.attack && left.began != SeatedPath::of(brain));
    if path.is_some() || live {
        brain.attack_turns.underway = Some(AttackUnderway { path, ..underway });
        return false;
    }
    brain.attack_turns.underway = None;
    may_attack(brain)
}

/// Mid-attack, the one target the NPC may have: whom its attack began on, or
/// nobody once that body is gone or on another life. `None` when it is in no
/// attack.
pub(crate) fn kept(
    registry: &EntityRegistry,
    brain: &BrainComponent,
    from: Vec3,
) -> Option<Option<TargetPawn>> {
    let underway = brain.attack_turns.underway?;
    Some(
        target_candidate(registry, underway.target, from)
            .map(|candidate| candidate.target)
            .filter(|target| target.life == underway.target_life),
    )
}

/// The marked attack the active path runs, `before` being the one it ran.
fn path_attack(brain: &BrainComponent, before: Option<PathAttack>) -> Option<PathAttack> {
    let attack = path_mark(brain)?;
    let before = before.filter(|before| before.attack == attack);
    let releasing = match phase(brain, attack, before.is_some())? {
        Phase::Actionless => false,
        Phase::Release => true,
    };
    let released = before.is_some_and(|before| before.released);
    (released || brain.attack_turns.holds_attack(attack)).then(|| PathAttack {
        attack,
        began: before.map_or_else(|| SeatedPath::of(brain), |before| before.began),
        released: released || releasing,
        moment_ahead: releasing && clip_clock::awaits_moment(brain),
    })
}

enum Phase {
    /// A wind-up, or once released the recovery.
    Actionless,
    Release,
}

/// Where the leaf stands in its path's marked `attack`; `None` while it only
/// waits to attack or has finished. `begun`: the attack ran on into this leaf.
fn phase(brain: &BrainComponent, attack: u16, begun: bool) -> Option<Phase> {
    let depth = brain.active_depth().checked_sub(1)?;
    let (_, leaf) = brain.activity_at_depth(depth)?;
    // A stance release's own rows end it, once its moments are spent.
    if clip_clock::is_release(brain) || clip_clock::awaits_moment(brain) {
        return Some(Phase::Release);
    }
    if offers_attack(leaf) {
        // Once it has struck, only a recovery of its own keeps a hand-written
        // strike going: a marked leaf may dwell through its whole cooldown.
        let struck = brain.activity_attack_count(depth)? > 0 || clip_clock::moment_spent(brain);
        let runs_on = if struck {
            leads_to_recovery(brain, depth, attack)
        } else {
            begun
        };
        return runs_on.then_some(Phase::Release);
    }
    (!waits_under_mark(leaf)).then_some(Phase::Actionless)
}

/// Whether the leaf's own rows lead to an actionless activity of the same
/// marked attack.
fn leads_to_recovery(brain: &BrainComponent, depth: usize, attack: u16) -> bool {
    let (Some((name, leaf)), Some(envelope)) = (
        brain.activity_at_depth(depth),
        brain.envelope_at_depth(depth),
    ) else {
        return false;
    };
    let rows = envelope.transitions.get(name).into_iter().flatten();
    rows.filter_map(|row| envelope.activities.get(&row.to))
        .any(|next| {
            let marked = match next.attack_turn.as_deref() {
                Some(mark) => attack_index(&brain.graph, mark) == Some(attack),
                // Both under an ancestor's mark.
                None => leaf.attack_turn.is_none() && !waits_under_mark(next),
            };
            marked && !offers_attack(next)
        })
}

/// Whether the leaf fires nothing and waits for nothing: a wind-up or a
/// recovery, under whatever mark holds.
pub(crate) fn leaf_only_acts_out(brain: &BrainComponent) -> bool {
    brain
        .active_depth()
        .checked_sub(1)
        .and_then(|depth| brain.activity_at_depth(depth))
        .is_some_and(|(_, leaf)| !offers_attack(leaf) && !waits_under_mark(leaf))
}

/// An ancestor marked for a whole stance or fight holds its turn through the
/// rest and the approach below it, which are no part of the attack.
fn waits_under_mark(leaf: &BehaviorActivityDescriptor) -> bool {
    leaf.attack_turn.is_none()
        && (leaf.pose.is_some()
            || matches!(
                leaf.motion,
                Some(MotionVerb::ChaseTarget | MotionVerb::Strafe | MotionVerb::Reposition)
            ))
}

/// Whether `activity` fires an attack, by its own action or an offense row.
fn offers_attack(activity: &BehaviorActivityDescriptor) -> bool {
    matches!(activity.action, Some(ActionVerb::Attack { .. }))
        || activity.layers.values().any(|layer| match layer {
            BehaviorLayerDescriptor::Selector(entries) => entries.iter().any(|entry| {
                matches!(
                    entry,
                    BehaviorSelectorEntry::Row(row)
                        if matches!(row.action, Some(ActionVerb::Attack { .. }))
                )
            }),
            BehaviorLayerDescriptor::Graph(_) => false,
        })
}

/// Whether the path the rows left may begin an attack on this run. An enemy due
/// to stand down begins none.
fn may_attack(brain: &BrainComponent) -> bool {
    !brain.is_staggered()
        && !brain.stand_down_due
        && (path_mark(brain).is_some()
            || (0..brain.active_depth()).any(|depth| {
                brain
                    .activity_at_depth(depth)
                    .is_some_and(|(_, activity)| offers_attack(activity))
            }))
}

/// A turn granted since the last decide with no mark of the path's behind it:
/// a rest's queued row, which opens on it at the next decide.
fn holds_queued_grant(brain: &BrainComponent) -> bool {
    let mark = path_mark(brain);
    let turns = &brain.attack_turns;
    turns.held().any(|turn| {
        !turn.until_cooldown
            && mark != Some(turn.attack)
            && turn.granted_tick >= turns.last_decide_tick
    })
}
