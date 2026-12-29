// AI compute pass: evaluate each enemy snapshot into an outcome — target
// selection, guard facts, transitions, steering and the attack proposal.
// See: context/lib/entity_model.md §7c · context/lib/scripting.md §11

use std::sync::Arc;

use super::brain_scope::SelectorChoices;
use glam::Vec3;
use postretro_entities::components::brain::SeatedPath;
use postretro_entities::{EntityId, EntityRegistry, EntityStateComponent, LiveFactionSentiment};

use super::{FACTION_STATE_FIELD, heading};
use crate::ai_host::{AiStageFrame, ai_stage};
use crate::sim::cpu_stages::SimStage;

pub(super) fn entity_faction(registry: &EntityRegistry, entity: EntityId) -> f32 {
    registry
        .get_component::<EntityStateComponent>(entity)
        .map_or(0.0, |state| state.get(FACTION_STATE_FIELD))
}

use super::engine_floor::SteeringIntent;
use super::graph_eval::{action_for_path, engages_path, keeps_target};
use super::{EnemyOutcome, EnteredActivity};
use super::{attack_pace, attack_turns, clip_clock, engaged_motion, kept_target, launch, leap};
use crate::attack_cut::AttackCut;
use crate::nav::NavScratch;
use crate::weapon_controller::{AiWeaponControllers, WeaponAim};
use postretro_foundation::{ActionVerb, MotionVerb};

mod attack;
mod behavior_step;
mod committed;
mod sight;
mod swing;
mod target;

/// Pass 2: evaluate each immutable enemy snapshot into an outcome.
#[allow(clippy::too_many_arguments)] // orchestration keeps each compute-stage input explicit.
pub(super) fn evaluate(
    registry: &postretro_entities::EntityRegistry,
    snapshots: Vec<super::EnemySnapshot>,
    programs: &mut super::brain_programs::BrainPrograms,
    reseat_warned: &mut std::collections::HashSet<EntityId>,
    los_grace: &mut super::perception::LosGrace,
    tick_dt: f32,
    dt_ms: f32,
    nav_graph: Option<&crate::nav::NavGraph>,
    gate: crate::nav::NavGate<'_>,
    // Static geometry plus movers at this tick's pose: every sight test.
    collision_world: Option<&crate::collision::moving::CombinedCollisionWorld<'_>>,
    factions: &LiveFactionSentiment<'_>,
    turns: &attack_turns::AttackTurnRuntime,
    weapons: &AiWeaponControllers,
    clips: Option<&crate::scripting_systems::hit_zones::HitZoneStore>,
    cpu: Option<&AiStageFrame>,
    nav_scratch: &mut NavScratch,
    pawns: &super::pawn_index::PawnIndex,
    selector_memo: &mut std::collections::HashMap<EntityId, SelectorChoices>,
    decide_interval: u64,
    notice_on_sight: bool,
) -> Vec<super::EnemyOutcome> {
    let mut outcomes: Vec<EnemyOutcome> = Vec::with_capacity(snapshots.len());
    for (slot, snap) in snapshots.into_iter().enumerate() {
        // A brain the schedule skipped since its last run advances every
        // clock by all the ticks it missed: its whole tick runs with its step
        // scaled.
        let span = snap.span;
        // Facing turns over the whole span on a dormant run only: a move-up
        // run credits its clocks but turns, like steering, one ordinary tick.
        let facing_dt = if snap.dormant_decide.is_some() {
            tick_dt * span as f32
        } else {
            tick_dt
        };
        let tick_dt = tick_dt * span as f32;
        let one_tick_dt_ms = dt_ms;
        let dt_ms = dt_ms * span as f32;
        let mut brain = snap.brain;
        let mut graph_reseated = programs.take_reseat(snap.id);
        if graph_reseated {
            brain.reseat_to_initial();
        }
        // Validate the complete restored path before any consumer walks it.
        // Checking only the root misses a stale child index or a descendant
        // retained beneath a leaf; trusting an over-cap length also panics in
        // timer/counter slice operations.
        if !brain.has_valid_active_path() {
            if reseat_warned.insert(snap.id) {
                log::warn!(
                    "[AI] enemy {} carried an invalid behavior activity path; re-seating it \
                     to `{}`. Warned once per enemy.",
                    snap.id,
                    brain.graph.envelope.initial,
                );
            }
            graph_reseated |= brain.reseat_to_initial();
        }
        // A reseat takes the enemy out of the AI set: its turns, request and
        // clock name attacks of the graph it left.
        if graph_reseated {
            brain.attack_turns.clear();
        }
        // A swing in flight keeps its turn on a pawn that respawned.
        let graph = Arc::clone(&brain.graph);
        let swing_open = |attack| {
            attack_turns::attack_name(&graph, attack)
                .is_some_and(|name| weapons.swing_open(snap.id, name))
        };
        let clip_source = clip_clock::ClipSource {
            registry,
            clips,
            id: snap.id,
        };
        // A closed aggro gate stands this brain down even if it has reopened
        // since: the drop of target, slot and turns, and the reseat to
        // `initial`. A run under a gate still closed does the same below. A
        // committed swing ends first. Either way the selector rows recorded
        // before are stale then, so its first armed run decides afresh.
        if brain.stand_down_due
            && (graph_reseated
                || !committed::swings(
                    &brain,
                    &clip_source,
                    programs.get(snap.id),
                    weapons.any_swing_open(snap.id),
                ))
        {
            if brain.aggro_armed {
                brain.stand_down_closed_gate();
            }
            brain.stand_down_due = false;
            selector_memo.remove(&snap.id);
        }
        // A brain standing down records no rows.
        if !brain.acts() {
            selector_memo.remove(&snap.id);
        }
        // A brain back in the AI set recalls nothing from before it left.
        if snap.returned {
            selector_memo.remove(&snap.id);
        }
        // A decide tick runs acquisition, guards, selectors and combat-slot
        // choice; the ticks between act on its choices. Each enemy decides on
        // its own phase of the 15 Hz cycle, keyed on its identity, and at once
        // whenever it holds no selector rows for its path: a reseat, its first
        // run, its return to the AI set, its first armed run after a closed
        // aggro gate. A dormant run decides on every fourth dormant run
        // instead.
        let decide = snap.dormant_decide.unwrap_or_else(|| {
            crate::decide::decides_on(
                turns.tick,
                postretro_sim::npc_tiers::schedule_identity(&brain, snap.id),
                decide_interval,
            )
        }) || graph_reseated
            || selector_memo
                .get(&snap.id)
                .is_none_or(|choices| !choices.is_for(brain.active_path()));
        // The guard scope is shared across enemies: every enemy starts out
        // evaluating, and only an armed acting pass recalls its own choices.
        programs.scope_mut().begin_decide(brain.active_path());
        // Candidate refresh runs during selection below, before the established
        // brain damage-fact aging site. Advance the paired attacker ledger here
        // exactly once so `@candidate.timeSinceDamageFromCandidate` sees the
        // same post-tick age that `@brain.timeSinceDamageMs` later publishes.
        brain.age_recent_attackers_over(dt_ms, one_tick_dt_ms);
        // Awareness meters age with the run the same way: a meter a hit set
        // since the last run drains from the hit's tick.
        brain.awareness.age(dt_ms, one_tick_dt_ms);
        // Whether this NPC is mid-attack, before anything drops or ranks its
        // target. A reseat ends its attack, whose swings and burst end below.
        let attack_live = !graph_reseated && weapons.attack_live(snap.id);
        kept_target::begin_run(&mut brain, attack_live);
        // The respawn drop: whatever this NPC keeps about a pawn that
        // respawned since (its target and slot, turns, wait clock, ledger
        // entry, meter) goes before anything reads it, but for the turn of a
        // swing in flight. A stored difference of life counters, so a skipped
        // or dormant NPC cannot miss one.
        brain.drop_respawned(|pawn| pawns.life_of(pawn), swing_open);
        // Read the evaluating enemy's mutable faction once for the whole
        // compute pass. Candidate comparison consumes this scalar only on a
        // fresh scan; retained target lookup deliberately does not see it.
        let enemy_faction = entity_faction(registry, snap.id);
        // A home-distance guard is about the evaluating enemy alone, not its
        // target or whether this is a decide tick. Compute it once from this
        // tick's immutable position snapshot before either branch can suppress
        // target work.
        let distance_from_anchor = crate::nav::distance_xz(snap.position, brain.home_anchor);
        let prior_acquired_target = brain.acquired_target;
        let targeting_stage = ai_stage(cpu, SimStage::AiTargeting);
        let target_query = target::Query {
            id: snap.id,
            position: snap.position,
            enemy_faction,
            factions,
            pawns,
            nav_graph,
            collision_world,
            decide,
            notice_on_sight,
            one_tick_dt_ms,
        };
        let (target_selection, evaluate_acquisition) =
            target::select(registry, &mut brain, programs, target_query);
        drop(targeting_stage);
        let graph_stage = ai_stage(cpu, SimStage::AiGraph);

        // (1) Every named cooldown ticks down before the aggro gate and before
        // any guard reads its selected attack's value. Entries do not freeze
        // while another attack is current, nor disappear on a graph reseat.
        for remaining_ms in brain.attack_cooldown_remaining_ms.values_mut() {
            *remaining_ms = (*remaining_ms - dt_ms).max(0.0);
        }
        // Damage recency advances even while an activity entry is pending or
        // aggro is closed, matching the unconditional named-cooldown clock.
        // A hit since the last run ages one tick, never the run's whole span.
        brain.time_since_damage_ms = postretro_entities::components::brain::age_damage_clock(
            brain.time_since_damage_ms,
            dt_ms,
            one_tick_dt_ms,
        );
        // An entry edge observes a freshly zeroed activity clock. Once it has
        // been consumed, subsequent ticks advance the active clocks before
        // evaluating their transition rows. A transition later in this pass
        // resets its new suffix again, so no newly entered activity inherits a
        // fraction of its predecessor's tick.
        if !brain.entry_pending {
            brain.tick_activity_timers(dt_ms);
        }
        let recovered = std::mem::take(&mut brain.clip_clock.recovered);
        clip_clock::begin_tick(&mut brain, &clip_source, tick_dt);
        // Read before transitions: a `"*"` or ancestor row, or the flinch
        // route itself on a reaction already played out, can leave the
        // flinched activity this tick and clear its flinch.
        let flinched = brain.clip_clock.flinch.is_some();
        // A path seated before this tick's rows run (a reseat) has already
        // drawn over it.
        clip_clock::settle_entry(&mut brain, &clip_source);
        let mut animation_done = clip_clock::animation_done(&brain.clip_clock, &clip_source);
        // A path seated before this tick's rows run (a reseat) evaluates them
        // against the clip it is about to restart, not its predecessor's.
        if brain.entry_pending
            && let Some(entered) = clip_clock::entered_animation_done(&brain, &clip_source)
        {
            animation_done = entered;
        }

        drop(graph_stage);
        // The FINALLY selected pawn, one reading of it for the guard facts, the
        // graph's sight fact and the engine-floor fire gate below, so none can
        // disagree about which target they describe.
        let looker = sight::Looker {
            id: snap.id,
            position: snap.position,
            faction: enemy_faction,
            factions,
            nav_graph,
            gate,
            collision_world,
            span,
            evaluate_acquisition,
            cpu,
        };
        let mut sighting = sight::look(
            registry,
            &mut brain,
            los_grace,
            nav_scratch,
            &looker,
            target_selection,
            dt_ms,
        );
        let _graph_stage = ai_stage(cpu, SimStage::AiGraph);
        // Read before transitions: a stance release that resolved without
        // striking, left on this tick, starts its attack's cooldown below.
        let whiffed_release = clip_clock::whiffed_release(&brain);
        let whiff_speed = whiffed_release.map(|(_, attack)| {
            let name = attack_turns::attack_name(&brain.graph, attack).unwrap_or_default();
            attack_pace::speed_thousandths(&brain, registry, snap.id, name)
        });
        let left = SeatedPath::of(&brain);
        let step_inputs = behavior_step::Inputs {
            id: snap.id,
            slot,
            decide,
            position: snap.position,
            evaluate_acquisition,
            distance_from_anchor,
            animation_done,
            nav_graph,
        };
        let rows = behavior_step::take_rows(
            registry,
            &mut brain,
            programs,
            turns,
            &clip_source,
            selector_memo.get(&snap.id).copied(),
            &step_inputs,
            &sighting,
        );
        // One attack ran straight into the next, which may begin on another
        // target: rank them between the two, before the entered path moves,
        // aims or asks for its turn.
        if rows.transitioned && kept_target::next_attack_begins(&mut brain, attack_live) {
            let (selection, _) = target::select(registry, &mut brain, programs, target_query);
            if selection.map(|selection| selection.target) == sighting.target {
                sighting.selection = selection;
            } else {
                sighting = sight::look(
                    registry,
                    &mut brain,
                    los_grace,
                    nav_scratch,
                    &looker,
                    selection,
                    0.0,
                );
                behavior_step::retarget(
                    registry,
                    &brain,
                    programs,
                    turns,
                    &step_inputs,
                    &rows,
                    &sighting,
                );
            }
        }
        let behavior_step::Rows {
            transitioned,
            queued_attack,
            prior_standoff_distance,
            ..
        } = rows;
        let target_perception = sighting.perception;
        let target = sighting.target;
        let selected_distance = sighting.selected.map(|(_, distance, _)| distance);
        let enemy_eye_offset = target_perception
            .map(|perception| perception.enemy_eye - snap.position)
            .unwrap_or(Vec3::ZERO);
        let target_aim = target_perception.map(|perception| perception.target_aim);
        let behavior_step::Motion {
            resolved,
            steering,
            leap_spot_off_mesh,
        } = behavior_step::resolve_motion(registry, &mut brain, programs, &step_inputs, target);
        let motion = resolved.map(|motion| motion.verb);
        // The rows that could take a flinch route have run. The flinch stands
        // through the rest of this tick, so nothing proposes on its last one,
        // and apply ends it.
        let flinch_ends = clip_clock::flinch_ends_in_redraw(&brain, decide);

        // The acquired id is the cross-tick retention marker. Keep it while the
        // active path remains capable of engagement, even when an in-range move
        // selector currently resolves to `hold` and the committed leaf has no
        // action, and while the enemy is staggered. A transition to a genuinely
        // idle or position-goal path still clears it here.
        let resolved_position_goal = motion.is_some_and(MotionVerb::is_position_goal);
        let retains_target = target.is_some() && keeps_target(&brain, motion);
        (brain.acquired_target, brain.acquired_target_life) = match target {
            Some(target) if retains_target => (Some(target.entity), target.life),
            _ => (None, 0),
        };
        // No meter changes while the NPC holds a target.
        if let Some(target) = brain.acquired_target {
            brain.awareness.hold_target(target);
        }
        brain.retaliation_acquired_target = match sighting.selection {
            Some(selection)
                if retains_target
                    && selection.retaliation_acquired_target == Some(selection.target.entity) =>
            {
                Some(selection.target.entity)
            }
            _ => None,
        };

        // Resolved engagement remains the facing policy for ordinary chase and
        // action paths. Committed actionless aim is handled in `heading`.
        let engaged = target.is_some()
            && !resolved_position_goal
            && programs
                .with_entry_scope(snap.id, |bound, scope| engages_path(bound, scope, &brain))
                .unwrap_or(false);
        // The tactical line, read at decides with its margin: past the line an
        // engaged NPC routes toward its target and chooses no combat slot; it
        // chooses slots again once its target is the margin inside the line.
        // Only a decide or a lost target moves it, so the ticks between act on
        // the last decide's reading.
        match target {
            None => brain.beyond_tactical_range = false,
            Some(_) if !decide => {}
            Some(_) if !engaged => brain.beyond_tactical_range = false,
            Some(target) => {
                let line = programs.get(snap.id).map_or(
                    postretro_foundation::BehaviorGraphDescriptor::DEFAULT_TACTICAL_RANGE_M,
                    |entry| entry.tactical_range_m(),
                );
                let distance = crate::nav::distance_xz(snap.position, target.position);
                if distance > line {
                    brain.beyond_tactical_range = true;
                } else if distance
                    <= line - postretro_foundation::BehaviorGraphDescriptor::TACTICAL_RANGE_MARGIN_M
                {
                    brain.beyond_tactical_range = false;
                }
            }
        }
        let beyond_tactical_range = engaged && brain.beyond_tactical_range;
        // Past the tactical line every engaged motion verb routes toward the
        // target: no slot to walk to, and none stands still for want of one.
        // Overridden before heading, so facing reads the route it takes.
        let steering = match motion {
            Some(MotionVerb::ChaseTarget | MotionVerb::Strafe | MotionVerb::Reposition)
                if beyond_tactical_range =>
            {
                SteeringIntent::Chase
            }
            _ => steering,
        };

        let tick_heading = heading::resolve(
            registry,
            &mut brain,
            heading::HeadingQuery {
                id: snap.id,
                rotation: snap.rotation,
                motion,
                steering,
                engaged,
                retains_target,
                aim_direction: target_perception
                    .map(|perception| perception.target_aim - perception.enemy_eye),
                tick_dt: facing_dt,
                span,
            },
        );
        if flinch_ends {
            launch::end_flinch(&mut brain.launch);
        }
        let weapon_aim = target_perception.and_then(|perception| {
            Some(WeaponAim {
                origin: perception.enemy_eye,
                direction: (perception.target_aim - perception.enemy_eye).try_normalize()?,
            })
        });

        // A clip-timed attack proposes only on a run that reaches one of its
        // moments, each a chance of its own: a gate failing there is a whiff.
        // The moments a flinch closed are spent for the entry.
        // A shot line blocked where sight is clear fails no gate: the attack
        // is proposed as due, and apply holds it where it would have started.
        let entry_depth = brain.take_entry_pending();
        let moment = clip_clock::settle(
            &mut brain,
            &clip_source,
            entry_depth,
            tick_heading.travel_variant,
            span,
        );
        attack_pace::settle(
            &mut brain,
            programs.get(snap.id).map(|bound| bound.strike_attacks()),
            registry,
            snap.id,
            entry_depth.is_some(),
            left,
        );
        // A leap arrives at its spot by the moment the clock now reads, and
        // stands once the latch it steered on has closed.
        let (steering, leap_travel) = leap::pace(&brain, &clip_source, motion, steering);
        let attack_outcome = attack::propose(
            registry,
            &brain,
            programs,
            attack::Inputs {
                id: snap.id,
                clip_source,
                nav_graph,
                moment,
                target,
                selected_distance,
                target_perception,
                within_attack_tolerance: tick_heading.within_attack_tolerance,
                weapon_aim,
            },
        );
        attack::start_whiff_cooldown(
            &mut brain,
            programs,
            snap.id,
            whiffed_release.zip(whiff_speed),
            entry_depth,
        );

        let state_changed = graph_reseated || transitioned || entry_depth.is_some();
        let announce_entry = brain.take_entry_event_pending() && entry_depth.is_some();
        // An announced entry is an emission even without an authored
        // `on_enter`: the activity's entry sound plays regardless. The path
        // names the entered leaf in the graph the brain holds now.
        let entered = announce_entry.then(|| EnteredActivity {
            on_enter: brain
                .active_depth()
                .checked_sub(1)
                .and_then(|depth| brain.activity_at_depth(depth))
                .and_then(|(_, activity)| activity.on_enter.clone()),
            path: brain.active_path().to_vec(),
        });
        // The path's action sets the standoff and names the attack the path
        // fires now, which a burst another attack started does not count for.
        let (standoff_distance, path_attack) = programs
            .with_entry_scope(snap.id, |bound, scope| {
                action_for_path(bound, scope, &brain).and_then(|action| {
                    let ActionVerb::Attack { name, .. } = action else {
                        return None;
                    };
                    Some((
                        bound.standoff_distance(Some(action)),
                        attack_turns::attack_index(&brain.graph, name),
                    ))
                })
            })
            .flatten()
            .unwrap_or_else(|| (brain.graph.standoff_distance_for_action(None), None));
        // A strafer re-aims, and a reposition picks its ring, each decide.
        let engaged_ring = decide
            .then(|| {
                // Past the line the slot verbs keep no memory, so one chosen
                // again inside starts its bounds where slot choice starts.
                engaged_motion::plan(
                    &mut brain,
                    resolved.filter(|_| engaged && !beyond_tactical_range),
                    entry_depth,
                    target,
                    snap.position,
                    standoff_distance,
                )
            })
            .flatten();
        if decide && brain.acts() {
            let scope = programs.scope_mut();
            scope.record_decide(turns.tick, queued_attack);
            selector_memo.insert(snap.id, scope.selector_choices());
        }
        outcomes.push(EnemyOutcome {
            id: snap.id,
            span,
            dormant: snap.dormant_decide.is_some(),
            decide,
            position: snap.position,
            target,
            enemy_eye_offset,
            target_aim,
            prior_acquired_target,
            graph_reseated,
            state_changed,
            entry_depth,
            attack: attack_outcome,
            path_attack,
            weapon_aim,
            prior_standoff_distance,
            standoff_distance,
            entered,
            motion,
            steering,
            leap: leap_travel,
            leap_spot_off_mesh,
            engaged,
            facing_direction: tick_heading.facing_direction,
            travel_variant: tick_heading.travel_variant,
            combat_slot: None,
            engaged_ring,
            queued_attack,
            fresh_unmarked_grant: None,
            turnless_hold: false,
            attack_cut: AttackCut::read(&brain, flinched || recovered),
            flinch_ends,
            entry_over_flinch: flinched && brain.clip_clock.flinch.is_none(),
            brain,
        });
    }

    outcomes
}
