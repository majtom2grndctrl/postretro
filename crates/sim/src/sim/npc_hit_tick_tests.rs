// NPC body hit rules and age ordering through the authoritative tick.
// See: context/lib/entity_model.md §5, §7c.

use std::collections::BTreeMap;

use glam::Vec3;
use postretro_entities::components::{
    brain::BrainComponent,
    deferred_effect::{DeferredEffectComponent, DeferredEffectKind},
    entity_state::EntityStateComponent,
    health::{HealthComponent, Hitbox},
    inventory::Inventory,
};
use postretro_entities::{
    EntityId, EntityRegistry, HealthDescriptor, ImpactEventDescriptor, LifeStatesDescriptor,
    NpcBody, NpcLifeStateProfile, ScriptCtx, Transform,
};
use postretro_scripting_core::reaction_dispatch::ProgressTracker;
use serde_json::{Value, json};

use super::member_tick_test_fixtures::DT;
use super::projectile_stage::finish_spawn_tick;
use super::tests::{sim_command_at, trigger_movement, weapon_component};
use super::{PostMovementCommand, ProjectileSource, TickEvents, simulate_tick, spawn_projectile};
use crate::ai_host::AiTickResult;
use crate::collision::CollisionWorld;
use crate::impact_effects::{despawn, run_end_of_frame_removal_pass};
use crate::impact_policy::ImpactPolicyRuntime;
use crate::kinematic_mover::MoverTickStateTable;
use crate::scripting::builtins::data_archetype_test_fixtures::behavior_enemy_descriptor;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::traps::trap_test_fixtures;
use crate::weapon::ProjectileLaunch;

const FRONT: Vec3 = Vec3::new(0.0, 0.0, -2.0);
const REAR: Vec3 = Vec3::new(0.0, 0.0, -4.0);
const PELLET_CREDIT: &str = "test.body-pellet";
const SHOT_CREDIT: &str = "test.age-projectile";

fn life_states(ctx: &ScriptCtx) -> LifeStatesDescriptor {
    let mut data = ctx.data_registry.borrow_mut();
    data.default_npc_life_states = Some(LifeStatesDescriptor {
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
        ])
        .into(),
        rejoin: Default::default(),
        state_ids: Default::default(),
        table_revision: 0,
    });
    data.rebuild_life_state_table();
    // The impact binder knows the declared names. Only explicitly bound
    // targets use this table so the fixture can also place a stateless NPC.
    data.default_npc_life_states.clone().unwrap()
}

fn npc(
    registry: &mut EntityRegistry,
    position: Vec3,
    hp: f32,
    tags: &[&str],
    states: Option<&LifeStatesDescriptor>,
) -> EntityId {
    let id = registry
        .try_spawn(
            Transform {
                position,
                ..Transform::default()
            },
            &tags.iter().map(|tag| (*tag).to_owned()).collect::<Vec<_>>(),
        )
        .unwrap();
    let graph = behavior_enemy_descriptor("hit-test-enemy")
        .behavior
        .unwrap();
    registry
        .set_component(id, BrainComponent::from_graph(&graph))
        .unwrap();
    let mut health = HealthComponent::from_descriptor(&HealthDescriptor {
        max: 100.0,
        ..Default::default()
    });
    health.current = hp;
    health.hitbox = Some(Hitbox {
        half_extents: Vec3::splat(0.25),
        offset: Vec3::ZERO,
    });
    registry.set_component(id, health).unwrap();
    registry.bind_npc_life_states(id, states, None);
    id
}

fn shooter(registry: &mut EntityRegistry, pellets: u32) {
    let pawn = registry.spawn(Transform::default());
    let weapon = registry.spawn(Transform::default());
    let mut component = weapon_component(PELLET_CREDIT);
    component.pellet_count = pellets;
    registry.set_component(weapon, component).unwrap();
    let mut inventory = Inventory::default();
    inventory.wieldables[0] = Some(weapon);
    registry.set_component(pawn, inventory).unwrap();
    registry.set_component(pawn, trigger_movement()).unwrap();
    registry.mark_local_player_pawn(pawn).unwrap();
}

fn policy(tag: &str, rows: Vec<Value>) -> ImpactEventDescriptor {
    ImpactEventDescriptor {
        id: tag.into(),
        is_override: false,
        levels: Vec::new(),
        filter_tag: Some(tag.into()),
        policy: rows,
    }
}

fn health(registry: &EntityRegistry, id: EntityId) -> &HealthComponent {
    registry.get_component::<HealthComponent>(id).unwrap()
}

fn tick(
    ctx: &ScriptCtx,
    input_tick: u32,
    fire: bool,
    on_impact: impl FnMut(&mut EntityRegistry),
) -> TickEvents {
    simulate_tick(
        ctx.registry.clone(),
        &CollisionWorld::new(),
        &HitZoneStore::new(),
        None,
        postretro_collision::EnvironmentView::level_only(-9.81),
        None,
        0.0,
        &mut ProgressTracker::new(),
        |_, _, _, _| AiTickResult {
            events: Vec::new(),
            projectile_spawns: Vec::new(),
        },
        &[],
        &mut MoverTickStateTable::default(),
        &[],
        &sim_command_at(input_tick, fire, false),
        |_| PostMovementCommand {
            aim_origin: Vec3::ZERO,
            aim_direction: Vec3::NEG_Z,
        },
        DT,
        None,
        on_impact,
    )
}

#[test]
fn npc_hit_tick_ages_projectile_zero_before_later_pellet_corpse_entry() {
    let ctx = ScriptCtx::new();
    let states = life_states(&ctx);
    let mut impact = ImpactPolicyRuntime::new(ctx.clone());
    impact.replace_global_events(vec![policy(
        "enter-corpse",
        vec![json!({
            "primitive": "setLifeState", "target": "@impact.target",
            "args": { "state": "dead" },
        })],
    )]);
    let (later, earlier, projectile) = {
        let mut registry = ctx.registry.borrow_mut();
        registry.set_mod_corpse_budget(Some(1));
        // Allocate the pellet target first so entity registration order
        // differs from the order in which the deaths occur.
        let later = npc(&mut registry, FRONT, 10.0, &["enter-corpse"], Some(&states));
        let earlier = npc(&mut registry, FRONT + Vec3::X * 2.0, 10.0, &[], None);
        shooter(&mut registry, 2);
        let owner = registry.spawn(Transform::default());
        let launch = ProjectileLaunch::for_test(
            FRONT + Vec3::X * 2.0 + Vec3::Z,
            Vec3::NEG_Z,
            1.0 / DT,
            0.0,
            10.0,
            5.0,
            10.0,
            Vec3::ZERO,
            SHOT_CREDIT.into(),
            trap_test_fixtures::projectile(1.0 / DT),
            None,
        );
        let projectile = spawn_projectile(
            &mut registry,
            owner,
            owner,
            launch,
            None,
            ProjectileSource {
                weapon: None,
                activation: None,
                attackerless: true,
            },
        )
        .unwrap();
        finish_spawn_tick(&mut registry, [projectile]);
        (later, earlier, projectile)
    };

    let mut health_order = vec![(10.0, 10.0)];
    let events = tick(&ctx, 1, true, |registry| {
        let current = (
            health(registry, earlier).current,
            health(registry, later).current,
        );
        if health_order.last() != Some(&current) {
            health_order.push(current);
        }
        impact.evaluate_pending_in_registry(registry);
    });

    let [contact] = events.local_projectile_contacts.as_slice() else {
        panic!("one projectile hit in the pellet's tick");
    };
    assert_eq!(
        (contact.projectile, contact.target),
        (projectile, Some(earlier))
    );
    assert_eq!(
        events.weapon_impact_points.len(),
        2,
        "the local shell cast both pellets"
    );
    assert_eq!(health_order, [(10.0, 10.0), (0.0, 10.0), (0.0, 0.0)]);
    let mut registry = ctx.registry.borrow_mut();
    let entries = registry.take_npc_life_state_entries();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].state, "dead");
    assert_eq!(entries[0].tags, ["enter-corpse"]);
    assert_eq!(registry.counted_corpse_count(), 1);
    assert!(registry.is_leaving_frame(earlier));
    assert!(!registry.is_leaving_frame(later));
    run_end_of_frame_removal_pass(&mut registry, |_| {});
    assert!(!registry.exists(earlier));
    assert!(registry.exists(later));
}

#[test]
fn npc_hit_tick_local_pellets_stop_on_bodies_and_gib_a_timed_stateless_body() {
    for start in [Some("down"), Some("alive"), None] {
        let ctx = ScriptCtx::new();
        let states = life_states(&ctx);
        let timed = start.is_none();
        let mut impact = ImpactPolicyRuntime::new(ctx.clone());
        impact.replace_global_events(vec![
            policy(
                "pellet-probe",
                vec![
                    json!({
                        "primitive": "setState", "target": "@impact.target",
                        "args": { "name": "hits", "value": {
                            "op": "add",
                            "a": { "op": "input", "name": "@state.hits" },
                            "b": { "op": "const", "value": 1.0 },
                        } },
                    }),
                    json!({
                        "primitive": "setState", "target": "@impact.target",
                        "args": { "name": "afterHit", "value": { "op": "input", "name": "@impact.healthAfter" } },
                    }),
                ],
            ),
            policy(
                "gib-on-overkill",
                vec![json!({
                    "when": { "op": "le",
                        "a": { "op": "input", "name": "@impact.healthAfter" },
                        "b": { "op": "const", "value": -10.0 },
                    },
                    "do": [{ "primitive": "despawn", "target": "@impact.target", "args": {} }],
                })],
            ),
        ]);
        let (front, rear) = {
            let mut registry = ctx.registry.borrow_mut();
            let tags = if timed {
                &["pellet-probe", "gib-on-overkill"][..]
            } else {
                &["pellet-probe"][..]
            };
            let front = npc(&mut registry, FRONT, 0.0, tags, start.map(|_| &states));
            let rear = npc(&mut registry, REAR, 100.0, &["pellet-probe"], Some(&states));
            if start == Some("down") {
                assert!(registry.enter_npc_life_state(front, "down"));
            }
            if timed {
                despawn(&mut registry, front, Some(4_000.0));
            }
            shooter(&mut registry, 2);
            (front, rear)
        };

        tick(&ctx, 1, false, |registry| {
            impact.evaluate_pending_in_registry(registry)
        });
        if timed {
            let registry = ctx.registry.borrow();
            assert!(
                registry
                    .get_component::<HealthComponent>(front)
                    .unwrap()
                    .death_handled
            );
            let pending = &registry
                .get_component::<DeferredEffectComponent>(front)
                .unwrap()
                .pending;
            assert_eq!(pending.len(), 1);
            assert_eq!(pending[0].kind, DeferredEffectKind::Despawn);
            assert!(!registry.is_leaving_frame(front));
        }
        let events = tick(&ctx, 2, true, |registry| {
            impact.evaluate_pending_in_registry(registry)
        });
        assert_eq!(events.weapon_impact_points.len(), 2, "start: {start:?}");

        let mut registry = ctx.registry.borrow_mut();
        let state = registry
            .get_component::<EntityStateComponent>(front)
            .unwrap();
        assert_eq!(
            state.get("hits"),
            if timed { 1.0 } else { 2.0 },
            "start: {start:?}"
        );
        assert_eq!(state.get_opt("afterHit"), Some(-10.0), "start: {start:?}");
        let rear_state = registry
            .get_component::<EntityStateComponent>(rear)
            .unwrap();
        assert_eq!(rear_state.get_opt("afterHit"), None, "start: {start:?}");
        assert_eq!(
            registry
                .get_component::<HealthComponent>(rear)
                .unwrap()
                .current,
            100.0
        );
        assert_eq!(
            registry.npc_life_state_id(front),
            start.map(|name| states.state_ids[name])
        );
        assert_eq!(registry.is_leaving_frame(front), timed);
        if timed {
            assert!(
                registry
                    .get_component::<DeferredEffectComponent>(front)
                    .unwrap()
                    .pending
                    .is_empty()
            );
            assert!(registry.exists(front), "the gib leaves at frame end");
            run_end_of_frame_removal_pass(&mut registry, |_| {});
            assert!(!registry.exists(front));
        }
    }
}
