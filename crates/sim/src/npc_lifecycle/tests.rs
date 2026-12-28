use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use glam::Vec3;
use postretro_entities::components::{
    brain::BrainComponent,
    grant::{GrantOutcome, grant_health},
    health::{DamageContext, DamageProducer, HealthComponent, Hitbox, apply_damage_with_context},
};
use postretro_entities::{
    BehaviorGraphDescriptor, DataRegistry, EntityId, EntityRegistry, HealthDescriptor,
    LifeStatesDescriptor, NamedReaction, NpcBody, NpcLifeStateProfile, ProgressDescriptor,
    ReactionDescriptor, Transform,
};
use postretro_foundation::DamagePayload;
use postretro_test_log_capture::LogCapture;

use super::*;
use crate::impact_effects::{
    ImpactEffect, apply_effect, run_end_of_frame_removal_pass, tick_deferred_effects,
};
use crate::npc_perception::test_support::{Row, centre, residency, spawn_at, three_arenas};
use crate::npc_perception::{NpcPerception, PerceiveAll};
use crate::npc_tiers::NpcScheduler;
use crate::scripting_systems::health::{
    is_damage_target_eligible, shot_damage_eligible, splash_damage_eligible,
};
use crate::scripting_systems::hit_zones::{HitZoneStore, nearest_entity_hit};

#[cfg(debug_assertions)]
mod reload;

fn states(alive: u8, down: u8, dead: u8) -> LifeStatesDescriptor {
    LifeStatesDescriptor {
        initial: "alive".into(),
        states: Default::default(),
        npc_states: BTreeMap::from([
            ("alive".into(), NpcLifeStateProfile::default()),
            (
                "down".into(),
                NpcLifeStateProfile {
                    body: NpcBody::Down,
                    ..Default::default()
                },
            ),
            (
                "dead".into(),
                NpcLifeStateProfile {
                    body: NpcBody::Corpse,
                    shots_pass: true,
                    splash_pass: false,
                },
            ),
            (
                "solid".into(),
                NpcLifeStateProfile {
                    body: NpcBody::Corpse,
                    shots_pass: false,
                    splash_pass: true,
                },
            ),
        ])
        .into(),
        state_ids: BTreeMap::from([
            ("alive".into(), alive),
            ("down".into(), down),
            ("dead".into(), dead),
            ("solid".into(), 30),
        ])
        .into(),
        rejoin: Default::default(),
        table_revision: 0,
    }
}

fn spawn(registry: &mut EntityRegistry, life: Option<&LifeStatesDescriptor>) -> EntityId {
    let graph: BehaviorGraphDescriptor = serde_json::from_value(serde_json::json!({
        "initial": "idle",
        "activities": { "idle": { "motion": "hold" } },
        "transitions": {},
        "moveSpeed": 0.0,
    }))
    .unwrap();
    let id = registry
        .try_spawn(Transform::default(), &["wave".to_owned()])
        .unwrap();
    registry
        .set_component(id, BrainComponent::from_graph(&graph))
        .unwrap();
    registry
        .set_component(
            id,
            HealthComponent::from_descriptor(&HealthDescriptor {
                max: 10.0,
                ..Default::default()
            }),
        )
        .unwrap();
    registry.bind_npc_life_states(id, life, None);
    id
}

fn hit(registry: &mut EntityRegistry, id: EntityId, amount: f32) {
    assert!(apply_damage_with_context(
        registry,
        id,
        &DamagePayload {
            amount,
            impulse: glam::Vec3::ZERO,
            damage_type: None
        },
        DamageContext::new("test", DamageProducer::InTick),
    ));
}

fn health(registry: &EntityRegistry, id: EntityId) -> f32 {
    registry
        .get_component::<HealthComponent>(id)
        .unwrap()
        .current
}

fn write(registry: &mut EntityRegistry, id: EntityId, state: &str, after_ms: Option<f32>) {
    apply_effect(
        registry,
        id,
        &ImpactEffect::SetNpcLifeState {
            state: state.into(),
            after_ms,
        },
    );
}

fn settle(registry: &Rc<RefCell<EntityRegistry>>) {
    let _ = crate::sim::run_death_sweep_with_progress(registry, &mut ProgressTracker::new(), None);
}

fn drain_states(registry: &mut EntityRegistry) -> Vec<String> {
    registry
        .take_npc_life_state_entries()
        .into_iter()
        .map(|entry| entry.state)
        .collect()
}

fn init_progress(registry: &EntityRegistry, gates: &[(&str, &str)]) -> ProgressTracker {
    let mut data = DataRegistry::new();
    data.reactions = gates
        .iter()
        .map(|&(tag, name)| NamedReaction {
            name: name.to_owned(),
            unnamed: false,
            descriptor: ReactionDescriptor::Progress(ProgressDescriptor {
                tag: tag.to_owned(),
                at: 1.0,
                fire: name.to_owned(),
            }),
        })
        .collect();
    let mut progress = ProgressTracker::new();
    assert!(progress.initialize(&data, registry).is_empty());
    progress
}

#[test]
fn npc_deferred_states_keep_their_names_across_reload_and_drop_on_gib() {
    let mut r = EntityRegistry::new();
    let table = states(0, 1, 2);
    let id = spawn(&mut r, Some(&table));
    write(&mut r, id, "alive", None);
    assert!(drain_states(&mut r).is_empty());

    write(&mut r, id, "down", None);
    write(&mut r, id, "alive", None);
    write(&mut r, id, "down", None);
    assert_eq!(drain_states(&mut r), ["down", "alive", "down"]);

    hit(&mut r, id, 10.0);
    apply_effect(
        &mut r,
        id,
        &ImpactEffect::SetHealth {
            value: 10.0,
            after_ms: Some(3000.0),
        },
    );
    write(&mut r, id, "alive", Some(3000.0));
    r.bind_npc_life_states(id, Some(&states(3, 4, 5)), Some("down"));
    tick_deferred_effects(&mut r, 2.0);
    assert_eq!(r.npc_life_state_id(id), Some(4));
    assert_eq!(health(&r, id), 0.0);
    assert!(drain_states(&mut r).is_empty());
    tick_deferred_effects(&mut r, 1.0);
    assert_eq!(r.npc_life_state_id(id), Some(3));
    assert_eq!(health(&r, id), 10.0);
    assert_eq!(drain_states(&mut r), ["alive"]);

    write(&mut r, id, "down", None);
    write(&mut r, id, "alive", Some(3000.0));
    write(&mut r, id, "dead", None);
    apply_effect(&mut r, id, &ImpactEffect::Despawn { after_ms: None });
    tick_deferred_effects(&mut r, 3.0);
    run_end_of_frame_removal_pass(&mut r, |removal| assert_eq!(removal.entity, id));
    assert_eq!(drain_states(&mut r), ["down", "dead"]);
}

#[test]
fn npc_deferred_despawn_obeys_order_and_retains_entry_tags_at_removal() {
    for (state_first, despawn_ms, expect_entry) in [
        (true, 500.0, true),
        (false, 500.0, false),
        (true, 250.0, false),
    ] {
        let mut r = EntityRegistry::new();
        let table = states(0, 1, 2);
        let id = spawn(&mut r, Some(&table));
        let survivor = spawn(&mut r, Some(&table));
        r.set_tags(id, vec!["wave".into(), "first".into()]).unwrap();
        let mut progress = init_progress(&r, &[("wave", "wave-clear"), ("first", "first-clear")]);
        hit(&mut r, id, 10.0);
        let despawn = ImpactEffect::Despawn {
            after_ms: Some(despawn_ms),
        };
        if state_first {
            write(&mut r, id, "dead", Some(500.0));
        }
        apply_effect(&mut r, id, &despawn);
        if !state_first {
            write(&mut r, id, "dead", Some(500.0));
        }
        tick_deferred_effects(&mut r, 0.25);
        assert_eq!(r.is_leaving_frame(id), despawn_ms == 250.0);
        tick_deferred_effects(&mut r, 0.25);
        r.set_tags(id, vec!["after-entry".into()]).unwrap();
        let capture = LogCapture::start();
        let mut fired = Vec::new();
        run_end_of_frame_removal_pass(&mut r, |removal| {
            assert_eq!(removal.is_kill(), expect_entry);
            fired.extend(removal.report_to_progress(&mut progress));
        });
        assert_eq!(
            fired,
            if expect_entry {
                &["first-clear"][..]
            } else {
                &[]
            }
        );
        write(&mut r, survivor, "dead", None);
        assert_eq!(sweep(&mut r, &mut progress, None), ["wave-clear"]);
        let entries = r.take_npc_life_state_entries();
        assert_eq!(entries.len(), 1 + usize::from(expect_entry));
        if expect_entry {
            assert_eq!(entries[0].tags, ["wave", "first"]);
        }
        assert_eq!(
            capture
                .records()
                .iter()
                .filter(|record| { record.message.contains("without a corpse life state") })
                .count(),
            usize::from(!expect_entry)
        );
    }
}

#[test]
fn stateless_npc_revives_until_the_sweep_then_refuses_positive_writes_and_grants() {
    let r = Rc::new(RefCell::new(EntityRegistry::new()));
    let id = spawn(&mut r.borrow_mut(), None);
    hit(&mut r.borrow_mut(), id, 10.0);
    assert_eq!(
        grant_health(&mut r.borrow_mut(), id, 1.0),
        GrantOutcome::Applied
    );
    settle(&r);
    assert_eq!(r.borrow().counted_corpse_count(), 0);
    assert_eq!(health(&r.borrow(), id), 1.0);

    hit(&mut r.borrow_mut(), id, 1.0);
    settle(&r);
    assert_eq!(r.borrow().counted_corpse_count(), 1);
    let capture = LogCapture::start();
    for after_ms in [None, Some(0.0)] {
        apply_effect(
            &mut r.borrow_mut(),
            id,
            &ImpactEffect::SetHealth {
                value: 10.0,
                after_ms,
            },
        );
    }
    tick_deferred_effects(&mut r.borrow_mut(), 1.0);
    assert_eq!(
        grant_health(&mut r.borrow_mut(), id, 1.0),
        GrantOutcome::SkippedRevive
    );
    assert_eq!(health(&r.borrow(), id), 0.0);
    assert_eq!(
        capture
            .records()
            .iter()
            .filter(|record| record.message.contains("cannot revive"))
            .count(),
        1
    );
}

#[test]
fn stateless_npc_refuses_a_three_second_health_write_at_landing() {
    for queue_before_death in [false, true] {
        let mut r = EntityRegistry::new();
        let id = spawn(&mut r, None);
        let mut progress = init_progress(&r, &[("wave", "wave-clear")]);
        let heal = ImpactEffect::SetHealth {
            value: 10.0,
            after_ms: None,
        };
        hit(&mut r, id, 2.0);
        apply_effect(&mut r, id, &heal);
        assert!((health(&r, id) - 10.0).abs() < f32::EPSILON);
        let delayed = ImpactEffect::SetHealth {
            value: 10.0,
            after_ms: Some(3000.0),
        };
        if queue_before_death {
            apply_effect(&mut r, id, &delayed);
        }
        hit(&mut r, id, 10.0);
        if !queue_before_death {
            apply_effect(&mut r, id, &delayed);
        }

        let capture = LogCapture::start();
        crate::scripting_systems::health::sweep_deaths(&mut r);
        assert_eq!(sweep(&mut r, &mut progress, None), ["wave-clear"]);
        assert_eq!(r.counted_corpse_count(), 1);
        tick_deferred_effects(&mut r, 2.0);
        capture.assert_not_logged(log::Level::Warn, "cannot revive");
        tick_deferred_effects(&mut r, 1.0);
        capture.assert_logged_once(log::Level::Warn, "cannot revive");
        assert!(health(&r, id).abs() < f32::EPSILON);
        assert!(sweep(&mut r, &mut progress, None).is_empty());
        assert_eq!(r.counted_corpse_count(), 1);
    }
}

#[test]
fn npc_body_settlement_excludes_a_dead_player_pawn() {
    let registry = Rc::new(RefCell::new(EntityRegistry::new()));
    let (pawn, mut progress) = {
        let mut r = registry.borrow_mut();
        let pawn = spawn(&mut r, None);
        r.remove_component::<BrainComponent>(pawn).unwrap();
        r.set_component(pawn, crate::trigger_bindings::group_tick_tests::movement())
            .unwrap();
        r.mark_local_player_pawn(pawn).unwrap();
        r.set_mod_corpse_budget(Some(0));
        let progress = init_progress(&r, &[("wave", "wave-clear")]);
        hit(&mut r, pawn, 10.0);
        (pawn, progress)
    };
    let (death, npc_progress) =
        crate::sim::run_death_sweep_with_progress(&registry, &mut progress, None);
    assert_eq!(death, ["playerDied"]);
    assert!(npc_progress.is_empty());
    let r = registry.borrow();
    assert_eq!(r.counted_corpse_count(), 0);
    assert!(!r.is_leaving_frame(pawn));
}

#[test]
fn npc_body_hits_and_ai_eligibility_follow_state_even_during_timed_removal() {
    let mut r = EntityRegistry::new();
    let stateful = spawn(&mut r, Some(&states(0, 1, 2)));
    let stateless = spawn(&mut r, None);
    let despawn = ImpactEffect::Despawn {
        after_ms: Some(4000.0),
    };
    for (id, state, shots, splash) in [
        (stateful, None, false, false),
        (stateful, Some("down"), true, true),
        (stateful, Some("dead"), false, true),
        (stateful, Some("solid"), true, false),
        (stateless, None, true, true),
    ] {
        if let Some(state) = state {
            write(&mut r, id, state, None);
        }
        if id == stateless {
            hit(&mut r, id, 10.0);
        }
        apply_effect(&mut r, id, &despawn);
        assert_eq!(shot_damage_eligible(&r, id, false), shots);
        assert_eq!(shot_damage_eligible(&r, id, true), shots);
        assert_eq!(splash_damage_eligible(&r, id), splash);
        assert!(!is_damage_target_eligible(&r, id));
    }
}

// Regression: a blast still counted a held corpse among its targets, though it
// passed over the living NPC beside it.
#[test]
fn a_held_npc_is_no_blasts_target_alive_or_dead_until_the_level_is_let_go() {
    let mut r = EntityRegistry::new();
    let table = states(0, 1, 2);
    let living = spawn(&mut r, Some(&table));
    let corpse = spawn(&mut r, Some(&table));
    write(&mut r, corpse, "dead", None);
    r.hold_level();
    assert!(!is_damage_target_eligible(&r, living));
    assert!(!splash_damage_eligible(&r, living));
    assert!(!splash_damage_eligible(&r, corpse));

    r.release_level_hold();
    assert!(is_damage_target_eligible(&r, living));
    assert!(splash_damage_eligible(&r, living));
    assert!(splash_damage_eligible(&r, corpse));
}

// Production change this catches: a kill of the level's counted, or its corpse
// given a slot, while the level is held.
#[test]
fn a_dead_npc_counts_as_a_kill_once_the_level_is_let_go() {
    let mut r = EntityRegistry::new();
    let id = spawn(&mut r, None);
    let mut progress = init_progress(&r, &[("wave", "wave-clear")]);
    hit(&mut r, id, 10.0);
    crate::scripting_systems::health::sweep_deaths(&mut r);
    r.hold_level();
    assert!(sweep(&mut r, &mut progress, None).is_empty());
    assert_eq!(r.counted_corpse_count(), 0);

    r.release_level_hold();
    assert_eq!(sweep(&mut r, &mut progress, None), ["wave-clear"]);
    assert_eq!(r.counted_corpse_count(), 1);
}

#[test]
fn npc_budget_keeps_age_for_an_unswept_round_trip_but_ages_a_swept_return_newest() {
    for (leave_corpse, sweep_alive) in [(false, false), (true, false), (true, true)] {
        let r = Rc::new(RefCell::new(EntityRegistry::new()));
        let table = states(0, 1, 2);
        let (old, new) = {
            let mut r = r.borrow_mut();
            r.set_mod_corpse_budget(Some(2));
            let a = spawn(&mut r, Some(&table));
            let b = spawn(&mut r, Some(&table));
            write(&mut r, a, "dead", None);
            write(&mut r, b, "dead", None);
            (a, b)
        };
        settle(&r);
        if leave_corpse {
            write(&mut r.borrow_mut(), old, "alive", None);
            if sweep_alive {
                settle(&r);
            }
        }
        write(&mut r.borrow_mut(), old, "solid", None);
        r.borrow_mut().set_mod_corpse_budget(Some(1));
        settle(&r);
        settle(&r);
        assert_eq!(r.borrow().counted_corpse_count(), 1);
        assert_eq!(r.borrow().is_leaving_frame(old), !sweep_alive);
        assert_eq!(r.borrow().is_leaving_frame(new), sweep_alive);
        r.borrow_mut().clear_for_level_unload();
        assert_eq!(r.borrow().counted_corpse_count(), 0);
        assert!(drain_states(&mut r.borrow_mut()).is_empty());
    }
}

#[test]
fn npc_budget_keeps_sweep_age_ahead_of_same_tick_death_order() {
    for has_retained_corpse in [false, true] {
        let mut r = EntityRegistry::new();
        let mut progress = ProgressTracker::new();
        let table = states(0, 1, 2);
        let row = three_arenas();
        let pawn = spawn_at(&mut r, centre(&row, 0));
        let mut scheduler = NpcScheduler::new(NpcPerception::new(30, 0, Default::default()));
        scheduler.perception.step(&row, &r, [pawn]);
        let place = |r: &mut EntityRegistry, states, cell| {
            let id = spawn(r, states);
            let position = centre(&row, cell);
            r.set_component(
                id,
                Transform {
                    position,
                    ..Transform::default()
                },
            )
            .unwrap();
            id
        };
        let budget = 1 + usize::from(has_retained_corpse);
        r.set_mod_corpse_budget(Some(budget as u32));
        let retained = has_retained_corpse.then(|| {
            let id = place(&mut r, Some(&table), 12);
            write(&mut r, id, "dead", None);
            sweep(&mut r, &mut progress, None);
            id
        });
        assert_eq!(r.counted_corpse_count(), budget - 1);

        // Spawn in reverse order. A stateless zero crossing from the earlier
        // damage producer is older than the later policy's named corpse entry.
        let later = place(&mut r, Some(&table), 16);
        let earlier = place(&mut r, None, 25);
        hit(&mut r, earlier, 10.0);
        write(&mut r, later, "dead", None);
        sweep(
            &mut r,
            &mut progress,
            Some(ScheduleInput {
                level: &row,
                scheduler: &mut scheduler,
            }),
        );

        assert_eq!(r.counted_corpse_count(), budget);
        assert!(!r.is_leaving_frame(later));
        assert_eq!(r.is_leaving_frame(earlier), retained.is_none());
        if let Some(retained) = retained {
            assert!(r.is_leaving_frame(retained));
        }
    }
}

#[test]
fn npc_budget_prefers_oldest_unperceived_with_age_only_fallbacks() {
    for (case, row, camera_cells, fallback, evicts_oldest) in [
        ("split perception", three_arenas(), vec![0], None, false),
        (
            "both perceived",
            three_arenas(),
            vec![0, 10, 20],
            None,
            true,
        ),
        (
            "no id 51",
            Row {
                width: 2.0,
                residency: None,
            },
            vec![0],
            Some(PerceiveAll::NoResidencySet),
            true,
        ),
        (
            "no pawn",
            three_arenas(),
            vec![],
            Some(PerceiveAll::NoPerceiver),
            true,
        ),
        (
            "every pawn outside its camera set",
            Row {
                width: 2.0,
                residency: Some(residency(30, 32.0, |camera| {
                    if camera == 25 {
                        Vec::new()
                    } else {
                        vec![(camera, 0.0)]
                    }
                })),
            },
            vec![25, 25],
            Some(PerceiveAll::PerceiverOutsideCameraCells),
            true,
        ),
    ] {
        let mut r = EntityRegistry::new();
        let mut progress = ProgressTracker::new();
        let table = states(0, 1, 2);
        r.set_map_corpse_budget(Some(1));
        let old = spawn(&mut r, Some(&table));
        let new = spawn(&mut r, Some(&table));
        for (id, cell) in [(old, 4), (new, 24)] {
            r.set_component(
                id,
                Transform {
                    position: centre(&row, cell),
                    ..Transform::default()
                },
            )
            .unwrap();
        }
        let pawns: Vec<_> = camera_cells
            .into_iter()
            .map(|cell| spawn_at(&mut r, centre(&row, cell)))
            .collect();
        let mut scheduler = NpcScheduler::new(NpcPerception::new(30, 0, Default::default()));
        scheduler.perception.step(&row, &r, pawns.iter().copied());
        assert_eq!(scheduler.perception.perceives_all(), fallback, "{case}");

        write(&mut r, old, "dead", None);
        sweep(&mut r, &mut progress, None);
        write(&mut r, new, "dead", None);
        sweep(
            &mut r,
            &mut progress,
            Some(ScheduleInput {
                level: &row,
                scheduler: &mut scheduler,
            }),
        );

        assert_eq!(r.counted_corpse_count(), 1, "{case}");
        assert_eq!(r.is_leaving_frame(old), evicts_oldest, "{case}");
        assert_eq!(r.is_leaving_frame(new), !evicts_oldest, "{case}");
    }
}

#[test]
fn npc_budget_evicts_and_opens_a_ray_before_the_later_ticks_of_the_frame() {
    let mut r = EntityRegistry::new();
    let mut progress = ProgressTracker::new();
    let table = states(0, 1, 2);
    r.set_map_corpse_budget(Some(2));
    let [front, middle, back] = [2.0, 4.0, 6.0].map(|z| {
        let id = spawn(&mut r, Some(&table));
        r.set_component(
            id,
            Transform {
                position: Vec3::new(0.0, 0.0, z),
                ..Transform::default()
            },
        )
        .unwrap();
        let mut health = r.get_component::<HealthComponent>(id).unwrap().clone();
        health.hitbox = Some(Hitbox {
            half_extents: Vec3::splat(0.5),
            offset: Vec3::ZERO,
        });
        r.set_component(id, health).unwrap();
        write(&mut r, id, "solid", None);
        id
    });
    let zones = HitZoneStore::new();
    let ray = |r: &EntityRegistry| {
        nearest_entity_hit(r, &zones, 0.0, Vec3::ZERO, Vec3::Z, 8.0, 0.0).map(|hit| hit.target)
    };
    assert_eq!(ray(&r), Some(front));
    for _ in 0..3 {
        sweep(&mut r, &mut progress, None);
        assert!(r.exists(front));
        assert!(r.is_leaving_frame(front));
        assert!(!r.is_leaving_frame(middle));
        assert!(!r.is_leaving_frame(back));
        assert_eq!(r.counted_corpse_count(), 2);
        assert_eq!(ray(&r), Some(middle));
    }
    let mut removed = Vec::new();
    run_end_of_frame_removal_pass(&mut r, |removal| removed.push(removal.entity));
    assert_eq!(removed, [front]);
    assert_eq!(ray(&r), Some(middle));
}

#[test]
fn npc_budget_leaves_room_for_the_old_corpse_when_a_gib_and_exempt_boss_count() {
    let mut r = EntityRegistry::new();
    let table = states(0, 1, 2);
    r.set_map_corpse_budget(Some(1));
    let old = spawn(&mut r, Some(&table));
    let gib = spawn(&mut r, Some(&table));
    let boss = spawn(&mut r, Some(&table));
    r.set_tags(gib, vec!["gib".into(), "gate".into()]).unwrap();
    r.set_tags(boss, vec!["gate".into()]).unwrap();
    r.set_keep_corpse(boss);
    let mut progress = init_progress(&r, &[("gib", "gib-counted"), ("gate", "gate-open")]);

    write(&mut r, old, "dead", None);
    assert!(sweep(&mut r, &mut progress, None).is_empty());
    write(&mut r, gib, "dead", None);
    apply_effect(&mut r, gib, &ImpactEffect::Despawn { after_ms: None });
    assert_eq!(sweep(&mut r, &mut progress, None), ["gib-counted"]);
    assert_eq!(r.counted_corpse_count(), 1);
    assert!(!r.is_leaving_frame(old));
    run_end_of_frame_removal_pass(&mut r, |removal| {
        assert_eq!(removal.entity, gib);
        assert!(removal.report_to_progress(&mut progress).is_empty());
    });
    assert!(!r.exists(gib));

    write(&mut r, boss, "dead", None);
    assert_eq!(sweep(&mut r, &mut progress, None), ["gate-open"]);
    assert_eq!(r.counted_corpse_count(), 1);
    assert!(!r.is_leaving_frame(old));
    assert!(!r.is_leaving_frame(boss));

    let new = spawn(&mut r, Some(&table));
    write(&mut r, new, "dead", None);
    assert!(sweep(&mut r, &mut progress, None).is_empty());
    assert_eq!(r.counted_corpse_count(), 1);
    assert!(r.is_leaving_frame(old));
    assert!(!r.is_leaving_frame(new));
    assert!(!r.is_leaving_frame(boss));
}

#[test]
fn npc_budget_age_order_clears_gib_timed_despawn_revive_and_eviction() {
    let mut r = EntityRegistry::new();
    let table = states(0, 1, 2);
    r.set_mod_corpse_budget(Some(5));
    let [gib, timed, revived, evicted, stays] = [(); 5].map(|_| {
        let id = spawn(&mut r, Some(&table));
        write(&mut r, id, "dead", None);
        id
    });
    let mut progress = ProgressTracker::new();
    sweep(&mut r, &mut progress, None);
    assert_eq!(r.counted_corpse_count(), 5);

    apply_effect(&mut r, gib, &ImpactEffect::Despawn { after_ms: None });
    apply_effect(
        &mut r,
        timed,
        &ImpactEffect::Despawn {
            after_ms: Some(500.0),
        },
    );
    write(&mut r, revived, "alive", None);
    tick_deferred_effects(&mut r, 0.5);
    r.set_mod_corpse_budget(Some(1));
    sweep(&mut r, &mut progress, None);
    let mut removed = Vec::new();
    run_end_of_frame_removal_pass(&mut r, |removal| removed.push(removal.entity));
    removed.sort_unstable();
    assert_eq!(removed, [gib, timed, evicted]);
    assert!(r.exists(revived));
    assert!(!r.npc_is_dead(revived));
    assert!(r.exists(stays));
    assert_eq!(r.counted_corpse_count(), 1);
    assert_eq!(r.take_counted_corpses(), [stays]);
}

#[test]
fn npc_budget_resolves_default_override_and_ceiling_before_retaining_corpses() {
    for (map, module, budget, warnings) in [
        (None, None, DEFAULT_CORPSE_BUDGET, 0),
        (None, Some(u32::MAX), MAX_CORPSE_BUDGET, 1),
        (Some(u32::MAX), Some(0), MAX_CORPSE_BUDGET, 1),
        (Some(0), Some(2), 0, 0),
    ] {
        let mut r = EntityRegistry::new();
        let table = states(0, 1, 2);
        r.set_map_corpse_budget(map);
        r.set_mod_corpse_budget(module);
        for index in 0..=budget {
            let id = spawn(&mut r, Some(&table));
            if index == 0 {
                r.set_tags(id, vec!["first".into()]).unwrap();
            }
        }
        let mut progress = init_progress(&r, &[("first", "first-dead")]);
        let ids: Vec<_> = r
            .iter_with_kind(ComponentKind::Brain)
            .map(|(id, _)| id)
            .collect();
        for id in ids.iter().copied() {
            write(&mut r, id, "dead", None);
        }
        let capture = LogCapture::start();
        assert_eq!(sweep(&mut r, &mut progress, None), ["first-dead"]);
        assert!(sweep(&mut r, &mut progress, None).is_empty());
        assert_eq!(r.counted_corpse_count(), budget as usize);
        assert_eq!(drain_states(&mut r), vec!["dead"; ids.len()]);
        assert!(r.exists(ids[0]));
        assert_eq!(
            capture
                .records()
                .iter()
                .filter(|record| record.level == log::Level::Warn
                    && record.message.contains("exceeds engine ceiling"))
                .count(),
            warnings
        );
        run_end_of_frame_removal_pass(&mut r, |removal| {
            assert_eq!(removal.entity, ids[0]);
            assert!(removal.report_to_progress(&mut progress).is_empty());
        });
        assert!(!r.exists(ids[0]));
        assert_eq!(
            r.iter_with_kind(ComponentKind::Brain).count(),
            budget as usize
        );
    }
}

#[test]
fn npc_budget_changes_take_effect_at_the_sweep_and_preserve_map_precedence() {
    for map in [None, Some(2)] {
        let mut r = EntityRegistry::new();
        let mut progress = ProgressTracker::new();
        let table = states(0, 1, 2);
        r.set_map_corpse_budget(map);
        r.set_mod_corpse_budget(Some(2));
        let [a, b] = [(); 2].map(|_| {
            let id = spawn(&mut r, Some(&table));
            write(&mut r, id, "dead", None);
            id
        });
        sweep(&mut r, &mut progress, None);
        assert_eq!(r.counted_corpse_count(), 2);
        r.set_mod_corpse_budget(Some(1));
        assert!(!r.is_leaving_frame(a));
        assert_eq!(r.counted_corpse_count(), 2);
        sweep(&mut r, &mut progress, None);
        let expected = map.unwrap_or(1) as usize;
        assert_eq!(r.counted_corpse_count(), expected);
        assert_eq!(r.is_leaving_frame(a), map.is_none());
        assert!(!r.is_leaving_frame(b));
        r.set_mod_corpse_budget(Some(4));
        sweep(&mut r, &mut progress, None);
        assert_eq!(r.counted_corpse_count(), expected);
        assert_eq!(r.is_leaving_frame(a), map.is_none());
        assert!(!r.is_leaving_frame(b));
    }
}

#[cfg(debug_assertions)]
fn staged_escort_manifest(
    root: &std::path::Path,
    ctx: &postretro_entities::ScriptCtx,
    runtime: &mut postretro_scripting_core::runtime::ScriptRuntime,
    states: serde_json::Value,
) -> postretro_entities::EntityTypeDescriptor {
    use postretro_scripting_core::runtime::StagedManifestCommitOutcome;
    use postretro_scripting_core::sequence::SequencedPrimitiveRegistry;
    use postretro_scripting_core::staged_manifest::StagedManifestBuildStatus;
    use serde_json::json;
    use std::time::{Duration, Instant};

    let mut manifest = json!({
        "id": "retained-spawner", "name": "Retained spawner", "version": "1",
        "corpses": { "budget": 0 },
        "entities": [{
            "canonicalName": "escort",
            "components": {
                "health": { "max": 10 },
                "behavior": {
                    "initial": "idle",
                    "activities": { "idle": { "animation": "idle", "motion": "hold" } },
                    "transitions": {},
                    "moveSpeed": 1,
                },
                "lifeStates": { "initial": "alive", "states": states },
            },
        }],
    });
    if states.is_null() {
        manifest["entities"][0]["components"]
            .as_object_mut()
            .unwrap()
            .remove("lifeStates");
    }
    std::fs::write(
        root.join("start-script.js"),
        format!("globalThis.__postretroModManifest = {manifest};"),
    )
    .unwrap();
    let generation = runtime
        .enqueue_staged_manifest_build(root)
        .unwrap()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let result = loop {
        if let Some(result) = runtime
            .poll_staged_manifest_builds()
            .into_iter()
            .find(|result| result.generation == generation)
        {
            break result;
        }
        assert!(
            Instant::now() < deadline,
            "staged manifest did not complete"
        );
        std::thread::sleep(Duration::from_millis(1));
    };
    assert!(
        matches!(result.status, StagedManifestBuildStatus::Built(_)),
        "{result:?}"
    );
    let outcome =
        runtime.commit_staged_manifest_result(&result, ctx, &SequencedPrimitiveRegistry::new());
    assert!(
        matches!(outcome, StagedManifestCommitOutcome::Committed { .. }),
        "{outcome:?}"
    );
    ctx.data_registry.borrow().entities[0].clone()
}

#[cfg(debug_assertions)]
#[test]
fn npc_budget_retains_placed_and_spawned_exemptions_after_staged_descriptor_reload() {
    use std::collections::HashSet;

    use postretro_entities::ScriptCtx;
    use postretro_entities::components::spawner::SpawnerComponent;
    use postretro_scripting_core::primitives_registry::PrimitiveRegistry;
    use postretro_scripting_core::runtime::{ScriptRuntime, ScriptRuntimeConfig};
    use serde_json::json;

    use crate::scripting::builtins::data_archetype_test_fixtures::placement;
    use crate::scripting::builtins::{apply_data_archetype_dispatch, entity_spawner};
    use crate::spawner::{SpawnContext, spawn_from_spawner_member};

    let root = tempfile::tempdir().unwrap();
    let ctx = ScriptCtx::new();
    let mut runtime = ScriptRuntime::new(
        &PrimitiveRegistry::new(),
        &ScriptRuntimeConfig::default(),
        &ctx,
    )
    .unwrap();
    let mut commit = |states| staged_escort_manifest(root.path(), &ctx, &mut runtime, states);

    let descriptor = commit(json!({ "alive": {}, "dead": { "body": "corpse" } }));
    let context = SpawnContext::default();
    context.replace_level_data(
        [("escort".to_owned(), descriptor.clone())].into(),
        None,
        &[],
    );
    let (spawner, retained, previous_state) = {
        let mut r = ctx.registry.borrow_mut();
        apply_data_archetype_dispatch(
            &[placement(
                "escort",
                &[("enabled_on_spawn", "1"), ("keep_corpse", "1")],
            )],
            &[descriptor],
            &HashSet::new(),
            &mut r,
            None,
        );
        let spawner = crate::scripting::builtins::handle_in_next_slot(
            entity_spawner::handle,
            &placement(
                "entity_spawner",
                &[
                    ("archetype", "escort"),
                    ("count", "1"),
                    ("keep_corpse", "1"),
                ],
            ),
            &mut r,
        )
        .unwrap();
        let mut component = r
            .get_component::<SpawnerComponent>(spawner)
            .unwrap()
            .clone();
        component.resolved = true;
        r.set_component(spawner, component).unwrap();
        spawn_from_spawner_member(&mut r, spawner, &context);
        let retained: Vec<_> = r
            .iter_with_kind(ComponentKind::Brain)
            .map(|(id, _)| id)
            .collect();
        assert_eq!(retained.len(), 2);
        assert!(drain_states(&mut r).is_empty());
        for &id in &retained {
            assert_eq!(r.npc_body(id), NpcBody::Living);
            write(&mut r, id, "alive", None);
            write(&mut r, id, "dead", None);
            assert!(r.keep_corpse(id));
            assert!(r.rays_pass(id));
        }
        assert_eq!(drain_states(&mut r), ["dead", "dead"]);
        let previous_state = r.npc_life_state_id(retained[0]);
        (spawner, retained, previous_state)
    };

    let refreshed = commit(json!({
        "alive": {}, "before": {}, "dead": { "body": "corpse", "shots": "stop" },
    }));
    context.refresh_npc_descriptors(&[refreshed]);
    let mut r = ctx.registry.borrow_mut();
    assert!(drain_states(&mut r).is_empty());
    for &id in &retained {
        assert_ne!(r.npc_life_state_id(id), previous_state);
        assert!(r.npc_is_dead(id));
        assert!(r.keep_corpse(id));
        assert!(!r.rays_pass(id));
    }
    spawn_from_spawner_member(&mut r, spawner, &context);
    let later = r
        .iter_with_kind(ComponentKind::Brain)
        .map(|(id, _)| id)
        .find(|id| !retained.contains(id))
        .expect("spawner still fires after descriptor reload");
    assert!(r.keep_corpse(later));
    write(&mut r, later, "dead", None);
    assert!(!r.rays_pass(later));
    sweep(&mut r, &mut ProgressTracker::new(), None);
    assert_eq!(r.counted_corpse_count(), 0);
    assert!(
        retained
            .into_iter()
            .chain([later])
            .all(|id| !r.is_leaving_frame(id))
    );
}

mod ordering;
