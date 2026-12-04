use std::{cell::RefCell, collections::BTreeMap, rc::Rc};

use postretro_entities::components::{
    brain::BrainComponent,
    grant::{GrantOutcome, grant_health},
    health::{DamageContext, DamageProducer, HealthComponent, apply_damage_with_context},
};
use postretro_entities::{
    BehaviorGraphDescriptor, EntityId, EntityRegistry, HealthDescriptor, LifeStatesDescriptor,
    NpcBody, NpcLifeStateProfile, Transform,
};
use postretro_foundation::DamagePayload;
use postretro_test_log_capture::LogCapture;

use super::*;
use crate::impact_effects::{
    ImpactEffect, apply_effect, run_end_of_frame_removal_pass, tick_deferred_effects,
};
use crate::scripting_systems::health::{
    is_damage_target_eligible, shot_damage_eligible, splash_damage_eligible,
};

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
    for (state_first, expect_entry) in [(true, true), (false, false)] {
        let mut r = EntityRegistry::new();
        let id = spawn(&mut r, Some(&states(0, 1, 2)));
        hit(&mut r, id, 10.0);
        let despawn = ImpactEffect::Despawn {
            after_ms: Some(500.0),
        };
        if state_first {
            write(&mut r, id, "dead", Some(500.0));
        }
        apply_effect(&mut r, id, &despawn);
        if !state_first {
            write(&mut r, id, "dead", Some(500.0));
        }
        tick_deferred_effects(&mut r, 0.5);
        r.set_tags(id, vec!["after-entry".into()]).unwrap();
        let capture = LogCapture::start();
        run_end_of_frame_removal_pass(&mut r, |removal| {
            assert_eq!(removal.is_kill(), expect_entry)
        });
        let entries = r.take_npc_life_state_entries();
        assert_eq!(entries.len(), usize::from(expect_entry));
        if let Some(entry) = entries.first() {
            assert_eq!(entry.tags, ["wave"]);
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

#[test]
fn npc_budget_keeps_age_for_an_unswept_round_trip_but_ages_a_swept_return_newest() {
    for sweep_alive in [false, true] {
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
        write(&mut r.borrow_mut(), old, "alive", None);
        if sweep_alive {
            settle(&r);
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
