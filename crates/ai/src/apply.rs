// Apply pass: turn each enemy's resolved outcome into registry writes, shots,
// draws and emissions, in outcome order.
// See: context/lib/entity_model.md §7c

mod commit;
mod draw;
mod late_switch;
mod steer;

use commit::{commit_attack_fire, commit_skipped_shot, commit_withheld_start, end_held_hold};
#[cfg(test)]
pub(super) use draw::should_switch_animation;
use draw::{entry_draws, make_own_draw, plan_own_draw};
use late_switch::{flinch_since_compute, recovered_since_compute};

use super::attack_turns;
use super::clip_clock;
use super::engine_floor::SteeringIntent;
use super::facing::{FACING_TURN_RATE, slewed_yaw_toward};
use super::graph_eval::speed_for_path;
use super::targeting::selected_target_alive;
use super::{
    AiTickResult, AttackOutcome, ENEMY_ATTACK_EVENT, ENEMY_ATTACK_SOURCE_ID, LocomotionIntent,
    PendingAttack,
};
use crate::agent_steering;
use crate::ai_host::AiHost;
use crate::emission::entity_emitter;
use crate::npc_launch::{self, LaunchInputs};
use crate::sim::EnemyProjectilePresentationSpawn;
use crate::weapon_controller::{AiWeaponControllers, WithheldStart};
use glam::Quat;
use postretro_entities::components::brain::{BrainComponent, EngagedMotionMemory};
use postretro_entities::components::health::{DamageContext, DamageProducer};
use postretro_entities::components::mesh::MeshComponent;
use postretro_entities::{AiCue, AiEmission, Transform};
use postretro_foundation::DamagePayload;
use std::borrow::Cow;
use std::collections::HashSet;

/// Pass 3: mutate the registry from resolved enemy outcomes.
#[allow(clippy::too_many_arguments)] // orchestration keeps each apply-stage input explicit.
pub(super) fn apply_outcomes<H>(
    registry: &mut postretro_entities::EntityRegistry,
    outcomes: Vec<super::EnemyOutcome>,
    tick_dt: f32,
    warned: &mut std::collections::HashSet<String>,
    blocked_warned: &mut std::collections::HashSet<postretro_entities::EntityId>,
    weapons: &mut AiWeaponControllers,
    turns: &mut attack_turns::AttackTurnRuntime,
    launch_inputs: LaunchInputs<'_>,
    host: &mut H,
) -> super::AiTickResult
where
    H: AiHost + ?Sized,
{
    let mut events: Vec<AiEmission> = Vec::new();
    // Posed joints for NPC muzzles, reused across this pass's launches.
    let mut pose_scratch = Vec::new();
    let mut projectile_spawns = Vec::new();
    // Once an entity crosses the terminal simulation gate in this batch, a
    // synchronous impact policy may restore positive health but cannot make a
    // pre-lethal AI decision current again. The next tick computes a fresh one.
    let mut invalidated_entities = HashSet::new();

    // Publish the complete compute-pass snapshot for every brain before any
    // outcome can run damage or callbacks. A contact attack may mutate a later
    // outcome's brain through the damage chokepoint; publishing that later
    // snapshot after the hit would restore its stale pre-hit perception state.
    // Each agent's steered speed follows the same published, post-transition
    // path, so steering (after AI) moves under an activity's `speed` from the
    // tick it is entered through the tick before it is left, and never under
    // one entered and left in this pass.
    for outcome in &outcomes {
        if !registry.is_inventory_owned(outcome.id) {
            let _ = registry.set_component(outcome.id, outcome.brain.clone());
            agent_steering::set_activity_speed(
                registry,
                outcome.id,
                speed_for_path(&outcome.brain),
            );
        }
    }

    for mut outcome in outcomes {
        // A brain the schedule skipped since its last run spends weapon
        // resources over every tick it missed. Facing slews over them only on
        // a dormant run; a move-up turns one ordinary tick, as compute's
        // heading predicted.
        let slew_dt = if outcome.dormant {
            tick_dt * outcome.span.max(1) as f32
        } else {
            tick_dt
        };
        let tick_dt = tick_dt * outcome.span.max(1) as f32;
        // Holding suspends world work without retiring private controller state.
        if registry.is_inventory_owned(outcome.id) {
            continue;
        }
        if outcome
            .target
            .is_some_and(|target| registry.is_inventory_owned(target.entity))
        {
            outcome.target = None;
            outcome.weapon_aim = None;
            outcome.facing_direction = None;
            outcome.combat_slot = None;
            // A slot verb's walk to its slot, chosen this decide or walked on
            // between decides, goes with the target.
            let slot_verb = outcome.engaged_ring.is_some()
                || !matches!(outcome.brain.engaged_motion, EngagedMotionMemory::None);
            if matches!(outcome.steering, SteeringIntent::Chase) || slot_verb {
                outcome.steering = SteeringIntent::Clear;
            }
        }
        let stopped = host.is_quiescent(registry, outcome.id)
            || registry
                .get_component::<BrainComponent>(outcome.id)
                .is_err();

        // The entered state's entry emission. Raised before this tick's
        // action so a reaction reads the state the brain is now IN. An enemy
        // stopped and brought back since compute is still in that state, and
        // nothing raises its entry again.
        if !stopped && let Some(entered) = outcome.entered.take() {
            events.push(AiEmission {
                sounds: None,
                action: None,
                shot_id: None,
                address: entered.on_enter.map(Cow::Owned),
                emitter: entity_emitter(registry, outcome.id),
                cue: AiCue::Entered {
                    graph: outcome.brain.graph.clone(),
                    path: entered.path,
                },
            });
        }

        // Earlier outcomes can synchronously damage or terminally inactivate a
        // later actor. Keep every compute snapshot published above, but do not
        // let that actor's stale outcome move, strike or draw.
        if stopped
            || invalidated_entities.contains(&outcome.id)
            || recovered_since_compute(registry, &outcome)
        {
            if registry.npc_death_has_settled(outcome.id)
                || registry
                    .get_component::<BrainComponent>(outcome.id)
                    .is_err()
            {
                weapons.remove_actor(outcome.id);
            } else {
                weapons.cancel_actor(outcome.id);
            }
            continue;
        }

        let path_state = agent_steering::path_state(registry, outcome.id);
        // The stride reads steering velocity alone: knockback never picks it.
        let locomotion_intent = if outcome.brain.aggro_armed {
            path_state
                .as_ref()
                .map(|path| LocomotionIntent::from_velocity(path.steering_velocity()))
                .unwrap_or(LocomotionIntent::STOPPED)
        } else {
            LocomotionIntent::STOPPED
        };

        // A reaction an earlier outcome's strike played on this enemy is a
        // flinch from here on, before the enemy moves or strikes.
        let entry_draws = entry_draws(&outcome, locomotion_intent.moving);
        flinch_since_compute(registry, launch_inputs.store, &mut outcome, entry_draws);

        steer::write_steering(
            registry,
            &outcome,
            path_state.as_ref(),
            warned,
            blocked_warned,
        );

        // Facing (yaw-only): compute chose this direction from the same
        // start-of-tick path state it used for the attack gate. Reusing it here
        // keeps the predicted post-slew heading and the transform write exactly
        // aligned. A committed hold-at-standoff aim therefore turns every tick
        // even before its firing leaf exposes an action.
        if let Some(direction) = outcome.facing_direction
            && let Ok(mut transform) = registry.get_component::<Transform>(outcome.id).cloned()
            && let Some(slewed_yaw) =
                slewed_yaw_toward(transform.rotation, direction, FACING_TURN_RATE * slew_dt)
        {
            transform.rotation = Quat::from_rotation_y(slewed_yaw);
            let _ = registry.set_component(outcome.id, transform);
        }

        // Fire: revalidate the selected target after every earlier outcome in
        // this batch. Compute deliberately left cooldown/count state untouched;
        // those fields commit only with an effect that can actually fire.
        // Contact attacks route their configured amount through the
        // allegiance gate and the chokepoint to the SELECTED target id.
        // Projectile attacks instead materialize a host-owned flight entity;
        // the shared projectile stage resolves its later contact through the
        // same gate and chokepoint.
        let mut weapon_request = None;
        let mut swing_request = None;
        let target_lives = outcome.target.is_some_and(|target| {
            !invalidated_entities.contains(&target.entity)
                && selected_target_alive(registry, target.entity)
        });
        // A fresh unmarked grant holds only if its attack starts this tick.
        let mut grant_started = false;
        // At its clip moment a swing starts whatever became of its target.
        if let Some(PendingAttack {
            effect: AttackOutcome::Swing { request },
            ..
        }) = outcome.attack.take_if(|pending| pending.swings_at_moment())
        {
            swing_request = Some(request);
        }
        if let (Some(pending), Some(target)) = (outcome.attack.take(), outcome.target)
            && target_lives
        {
            let attack_name = pending.attack_name.clone();
            let attack_fired = match pending.effect {
                // A surface that passes sight and stops shots stops the blow
                // too: nothing commits but the hold.
                AttackOutcome::Contact {
                    clip_moment,
                    shot_line_clear: false,
                    ..
                } => {
                    commit_withheld_start(
                        registry,
                        outcome.id,
                        &WithheldStart {
                            attack_name: pending.attack_name,
                            clip_moment,
                            held: true,
                        },
                    );
                    false
                }
                AttackOutcome::Contact {
                    damage,
                    damage_type,
                    ..
                } => {
                    let damage_type = registry.damage_type_index(damage_type.as_deref());
                    // A contact strike is the path's own attack.
                    if commit_attack_fire(
                        registry,
                        outcome.id,
                        pending.attack_name,
                        pending.cooldown_ms,
                        None,
                    ) {
                        // The swing landed, whatever its friendly-fire row
                        // leaves of the damage.
                        end_held_hold(registry, outcome.id, &attack_name);
                        let mut context =
                            DamageContext::new(ENEMY_ATTACK_SOURCE_ID, DamageProducer::InTick);
                        context.attacker = Some(outcome.id);
                        host.apply_contact_damage(
                            registry,
                            target.entity,
                            &DamagePayload {
                                amount: damage,
                                impulse: glam::Vec3::ZERO,
                                damage_type,
                            },
                            context,
                        );
                        // Observe the direct damage result before impact policy
                        // dispatch can synchronously recover it. Death-sweep
                        // latching remains downstream and untouched.
                        if host.is_quiescent(registry, target.entity) {
                            invalidated_entities.insert(target.entity);
                        }
                        host.on_impact(registry);
                        true
                    } else {
                        false
                    }
                }
                AttackOutcome::Projectile { request } => {
                    weapon_request = Some(request);
                    false
                }
                AttackOutcome::Swing { request } => {
                    swing_request = Some(request);
                    false
                }
            };
            grant_started |= attack_fired;
            if attack_fired {
                events.push(AiEmission {
                    sounds: None,
                    action: None,
                    shot_id: None,
                    address: Some(Cow::Borrowed(ENEMY_ATTACK_EVENT)),
                    emitter: entity_emitter(registry, outcome.id),
                    cue: AiCue::Attack {
                        graph: outcome.brain.graph.clone(),
                        attack: attack_name,
                    },
                });
            }
        }

        if registry.is_inventory_owned(outcome.id) {
            continue;
        }
        // The enemy's own strike can turn on it: stop it, or play a reaction.
        if host.is_quiescent(registry, outcome.id) || recovered_since_compute(registry, &outcome) {
            weapons.cancel_actor(outcome.id);
            continue;
        }
        flinch_since_compute(registry, launch_inputs.store, &mut outcome, entry_draws);

        // Existing executions advance even after the activity's first-fire
        // latch closes. Apply rechecks the selected target before the shared
        // executor may debit or produce this tick's immutable shot. A
        // flinch or a stagger cancels a burst in flight, with any shot due
        // this tick. A flinch does so even when a `"*"` or ancestor row, or
        // the flinch route on a reaction already played out, left the strike
        // this tick.
        // Cancelled before this tick's request, an attack the row entered
        // still starts.
        if outcome.attack_cut.cancels_burst() {
            weapons.cancel_actor(outcome.id);
        }
        if let Some(held) = swing_request.take_if(|request| !request.shot_line_clear)
            && weapons.takes_swing(registry, outcome.id, &held)
        {
            commit_withheld_start(
                registry,
                outcome.id,
                &WithheldStart {
                    attack_name: held.attack_name,
                    clip_moment: held.clip_moment,
                    held: true,
                },
            );
        }
        let swing_target = outcome.target.map(|target| target.entity);
        for swing in weapons.advance_swings(registry, outcome.id, swing_request, swing_target, host)
        {
            let granted = outcome
                .fresh_unmarked_grant
                .and_then(|attack| attack_turns::attack_name(&outcome.brain.graph, attack));
            grant_started |= granted == Some(swing.attack_name.as_str());
            if commit_attack_fire(
                registry,
                outcome.id,
                swing.attack_name.clone(),
                swing.recovery_ms,
                outcome.path_attack,
            ) {
                // The swing is out, whether or not it hits.
                end_held_hold(registry, outcome.id, &swing.attack_name);
                events.push(AiEmission {
                    sounds: Some(swing.sounds),
                    action: Some(swing.action),
                    shot_id: Some(swing.shot_id),
                    address: Some(Cow::Borrowed(ENEMY_ATTACK_EVENT)),
                    emitter: entity_emitter(registry, outcome.id),
                    cue: AiCue::Attack {
                        graph: outcome.brain.graph.clone(),
                        attack: swing.attack_name,
                    },
                });
            }
        }
        let weapon_aim = outcome.weapon_aim.filter(|_| {
            outcome.target.is_some_and(|target| {
                !invalidated_entities.contains(&target.entity)
                    && selected_target_alive(registry, target.entity)
                    && !host.is_quiescent(registry, target.entity)
            })
        });
        // The brain's own draw is planned before the launch, which reads
        // whether it lands; apply makes it below.
        let draw = plan_own_draw(registry, &outcome, locomotion_intent.moving);
        // Only an NPC with a shot to start or a burst in flight poses a
        // muzzle: the rest of the tick's aiming NPCs pay nothing here.
        let active_weapon = weapons.active_weapon(outcome.id);
        let shooting = active_weapon.is_some() || weapon_request.is_some();
        let shooter = weapon_aim.filter(|_| shooting).map(|eye_aim| {
            let mesh = registry.get_component::<MeshComponent>(outcome.id).ok();
            let aim = npc_launch::classify(
                mesh,
                &outcome.brain.clip_clock,
                outcome.brain.launch.airborne_presented,
                draw.own_draw,
                clip_clock::start_time(&outcome.brain.clip_clock, outcome.id),
            );
            let muzzles = match aim {
                npc_launch::Aim::Aiming { time } => {
                    let requested = weapon_request
                        .as_ref()
                        .map(|request| request.canonical_weapon.as_str())
                        .filter(|requested| active_weapon != Some(*requested));
                    let candidates: Vec<&str> =
                        active_weapon.into_iter().chain(requested).collect();
                    npc_launch::pose_muzzles(
                        registry,
                        outcome.id,
                        &outcome.brain.clip_clock,
                        time,
                        &candidates,
                        launch_inputs.descriptors,
                        launch_inputs.store,
                        &mut pose_scratch,
                    )
                }
                _ => Vec::new(),
            };
            npc_launch::NpcShooter {
                aim,
                eye_aim,
                eye: eye_aim.origin,
                // Compute sets both from one target perception; the eye
                // ray's point keeps a launch well-formed if they ever part.
                target_aim: outcome
                    .target_aim
                    .unwrap_or(eye_aim.origin + eye_aim.direction),
                world: launch_inputs.world,
                muzzles,
            }
        });
        let decide = |weapon: &str, radius: f32| match shooter.as_ref() {
            Some(shooter) => shooter.decide(weapon, radius),
            None => npc_launch::ShotLaunch::NotAiming,
        };
        let advance = weapons.advance_actor(
            registry,
            outcome.id,
            weapon_request,
            weapon_aim,
            &decide,
            tick_dt.max(0.0) * 1000.0,
            host,
        );
        let fire = advance.fired;
        let granted_attack = outcome
            .fresh_unmarked_grant
            .and_then(|attack| attack_turns::attack_name(&outcome.brain.graph, attack));
        grant_started |= granted_attack.is_some_and(|granted| {
            fire.as_ref()
                .is_some_and(|fire| fire.attack_name == granted)
                || weapons.executing_attack(outcome.id) == Some(granted)
                || weapons.swing_open(outcome.id, granted)
        });
        if let Some(skipped) = advance.skipped {
            commit_skipped_shot(registry, outcome.id, skipped, outcome.path_attack);
        }
        for withheld in [&advance.withheld_request, &advance.withheld]
            .into_iter()
            .flatten()
        {
            commit_withheld_start(registry, outcome.id, withheld);
        }
        if let Some(fire) = fire
            && commit_attack_fire(
                registry,
                outcome.id,
                fire.attack_name.clone(),
                fire.recovery_ms,
                outcome.path_attack,
            )
        {
            // Only the held attack's own launched shot ends its hold.
            end_held_hold(registry, outcome.id, &fire.attack_name);
            projectile_spawns.push(EnemyProjectilePresentationSpawn {
                projectile: fire.projectile,
                descriptor_class: fire.projectile_class,
            });
            events.push(AiEmission {
                sounds: Some(fire.sounds),
                action: Some(fire.action),
                shot_id: Some(fire.shot_id),
                address: Some(Cow::Borrowed(ENEMY_ATTACK_EVENT)),
                emitter: entity_emitter(registry, outcome.id),
                cue: AiCue::Attack {
                    graph: outcome.brain.graph.clone(),
                    attack: fire.attack_name,
                },
            });
        }

        if registry.is_inventory_owned(outcome.id) {
            continue;
        }

        let drawn = make_own_draw(registry, &outcome, draw, warned);
        // Fold the animation latches into whatever the component NOW holds. The
        // damage chokepoint and `on_impact` ran since the publish above, and
        // either can mutate this entity's brain (`apply_update_npc_state_to_brain`
        // writes exactly this component); writing the pre-callback snapshot back
        // would silently discard that. The animation latches are the only
        // fields this pass still owns. A missing component means the entity did
        // not survive the callbacks, and there is nothing to update.
        if let Ok(mut brain) = registry
            .get_component::<BrainComponent>(outcome.id)
            .cloned()
        {
            if let Some(attack) = outcome.fresh_unmarked_grant
                && !grant_started
            {
                turns.release_unstarted_grant(outcome.id, &mut brain.attack_turns, attack);
            }
            drawn.fold_into(&mut brain, &outcome, locomotion_intent.moving);
            let _ = registry.set_component(outcome.id, brain);
        }
    }

    AiTickResult {
        events,
        projectile_spawns,
    }
}
