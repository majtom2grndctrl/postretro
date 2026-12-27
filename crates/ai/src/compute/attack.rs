// One enemy's attack this tick: the proposal apply commits, and the cooldown a
// whiffed release starts.
// See: context/lib/entity_model.md §7c (Stances and attacks)

use postretro_entities::components::brain::BrainComponent;
use postretro_entities::components::weapon_speed::attack_speed;
use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::{ActionVerb, attack_speed_thousandths, composed_recovery_ms};

use crate::brain_programs::BrainPrograms;
use crate::graph_eval::action_for_path;
use crate::perception::EnemyTargetPerception;
use crate::targeting::{TargetPawn, selected_target_alive};
use crate::weapon_controller::{WeaponAim, WeaponAttackRequest};
use crate::{AttackOutcome, PendingAttack, attack_turns, clip_clock, perception};

use super::swing;

/// What the gates read of this tick, after transitions, heading and the clip
/// clock settled.
pub(super) struct Inputs<'a> {
    pub(super) id: EntityId,
    pub(super) clip_source: clip_clock::ClipSource<'a>,
    pub(super) nav_graph: Option<&'a crate::nav::NavGraph>,
    pub(super) moment: clip_clock::Moment,
    pub(super) target: Option<TargetPawn>,
    pub(super) selected_distance: Option<f32>,
    pub(super) target_perception: Option<EnemyTargetPerception>,
    pub(super) within_attack_tolerance: bool,
    pub(super) weapon_aim: Option<WeaponAim>,
}

/// The active firing leaf latches one graph-wide attack on its first clear
/// dwell tick. Its own cooldown must have elapsed, the SELECTED target must be
/// inside its effective range, and it must still be alive. The LOS and facing
/// gates read this tick's shared debounced perception and post-slew heading
/// respectively.
///
/// The range gate lets a graph declare the action without making it connect
/// from across the room. An unresolved action name configures no range and no
/// damage, so it never attacks.
///
/// Gating on the selected target's damage eligibility stops attack/event
/// spam against an already-dead or removal-committed pawn and prevents
/// damaging a different co-op pawn than the one this enemy chose.
pub(super) fn propose(
    registry: &EntityRegistry,
    brain: &BrainComponent,
    programs: &mut BrainPrograms,
    inputs: Inputs<'_>,
) -> Option<PendingAttack> {
    let Inputs {
        id,
        clip_source: _,
        nav_graph: _,
        moment,
        target,
        selected_distance,
        target_perception,
        within_attack_tolerance,
        weapon_aim,
    } = inputs;
    // Nothing starts while a flinch or a redraw holds the enemy's attacks.
    if !moment.allows_proposal() || clip_clock::holds_attacks(brain, registry, id) {
        return None;
    }
    // A repeating release strikes once per pass at its moment, under one
    // turn: a later pass ignores the cooldown its first hit started, and
    // each hit restarts it, so it runs from the release's last hit.
    let strike_limit = clip_clock::strike_limit(brain, moment);
    let leaf_strikes = brain
        .active_depth()
        .checked_sub(1)
        .and_then(|depth| brain.activity_attack_count(depth));
    let later_pass = strike_limit > 1 && leaf_strikes.is_some_and(|strikes| strikes > 0);
    let swing = leaf_strikes
        .is_some_and(|strikes| strikes < strike_limit)
        .then(|| {
            programs.with_entry_scope(id, |bound, scope| {
                let ActionVerb::Attack { name, .. } = action_for_path(bound, scope, brain)? else {
                    return None;
                };
                let strike = bound.strike_attacks().get(name)?;
                let cooling = brain
                    .attack_cooldown_remaining_ms
                    .get(name)
                    .is_some_and(|remaining| *remaining > 0.0);
                if cooling && !later_pass {
                    return None;
                }
                swing::propose(registry, brain, name, strike, later_pass, &inputs)
            })
        })
        .flatten()
        .flatten();
    if swing.is_some() {
        return swing;
    }
    let clip_moment = moment == clip_clock::Moment::Reached;
    let shot_line_clear = target_perception.is_some_and(|perception| perception.shot_line_clear);
    if let Some(firing_leaf_depth) = brain.active_depth().checked_sub(1)
        && let (Some(target), Some(distance)) = (target, selected_distance)
        && brain
            .activity_attack_count(firing_leaf_depth)
            .is_some_and(|strikes| strikes < strike_limit)
        && selected_target_alive(registry, target.entity)
        && perception::fire_gate(target_perception)
        && within_attack_tolerance
        && let Some((attack_name, cooldown_ms, outcome)) = programs
            .with_entry_scope(id, |bound, scope| {
                let action = action_for_path(bound, scope, brain)?;
                let ActionVerb::Attack { name, .. } = action else {
                    return None;
                };
                let attack = brain.graph.attacks.get(name)?;

                if !later_pass
                    && brain
                        .attack_cooldown_remaining_ms
                        .get(name)
                        .copied()
                        .unwrap_or(0.0)
                        > 0.0
                {
                    return None;
                }

                if attack.weapon.is_some() {
                    let resolved = bound.resolved_projectile_attack(name)?;
                    if distance > resolved.range() {
                        return None;
                    }

                    weapon_aim?;
                    Some((
                        name.clone(),
                        resolved.cooldown_ms(),
                        AttackOutcome::Projectile {
                            request: WeaponAttackRequest {
                                canonical_weapon: resolved.canonical_weapon_name().to_string(),
                                attack_name: name.clone(),
                                mode: resolved.mode(),
                                clip_moment,
                                shot_line_clear,
                            },
                        },
                    ))
                } else {
                    let (Some(damage), Some(max_range), Some(cooldown_ms)) =
                        (attack.damage, attack.max_range, attack.cooldown_ms)
                    else {
                        return None;
                    };
                    if distance > max_range {
                        return None;
                    }
                    let damage_type = attack
                        .damage_type
                        .as_ref()
                        .and_then(|handle| handle.handle("damageType").ok())
                        .map(|handle| handle.name().to_string());
                    Some((
                        name.clone(),
                        cooldown_ms,
                        AttackOutcome::Contact {
                            damage,
                            damage_type,
                            clip_moment,
                            shot_line_clear,
                        },
                    ))
                }
            })
            .flatten()
    {
        // This is only an immutable fire proposal. A target can become
        // dead or disappear while an earlier outcome applies, so the
        // mutable cooldown/count commit belongs beside the effect in apply.
        return Some(PendingAttack {
            attack_name,
            cooldown_ms,
            effect: outcome,
        });
    }
    None
}

/// The enemy committed: a stance release left having struck nothing,
/// every moment whiffed, starts its attack's cooldown as a hit would,
/// so a whiffed leap is not queued again at once. A release a flinch or a
/// recovery cut short is not a whiff, nor is one the enemy left staggered. Set
/// after this tick's proposal, which the entered path formed.
pub(super) fn start_whiff_cooldown(
    registry: &EntityRegistry,
    brain: &mut BrainComponent,
    programs: &mut BrainPrograms,
    id: EntityId,
    whiffed_release: Option<(usize, u16)>,
    entry_depth: Option<usize>,
) {
    if let Some((depth, attack)) = whiffed_release
        && !brain.is_staggered()
        && entry_depth.is_some_and(|entry| entry <= depth)
        && let Some((name, cooldown_ms)) =
            attack_turns::attack_name(&brain.graph, attack).and_then(|name| {
                let params = brain.graph.attacks.get(name)?;
                // At the speed its swing would have had.
                let swing_recovery = programs.get(id).and_then(|bound| {
                    let strike = bound.strike_attacks().get(name)?;
                    let speed = attack_speed_thousandths(attack_speed(registry, id));
                    Some(composed_recovery_ms(strike.recovery_ms, speed))
                });
                let cooldown_ms = if let Some(recovery_ms) = swing_recovery {
                    recovery_ms
                } else if params.weapon.is_some() {
                    programs
                        .with_entry_scope(id, |bound, _| {
                            bound
                                .resolved_projectile_attack(name)
                                .map(|resolved| resolved.cooldown_ms())
                        })
                        .flatten()?
                } else {
                    params.cooldown_ms?
                };
                Some((name.to_string(), cooldown_ms))
            })
    {
        brain.attack_cooldown_remaining_ms.insert(name, cooldown_ms);
    }
}
