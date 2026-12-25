// Full AI ticks on the existing clip rig, canonical equipment and real private
// WeaponComponents, sharing the clip-clock fixture and authoritative lifecycle sweep.
use super::*;

#[path = "queue_resource_tests.rs"]
mod queue_resources;
#[path = "npc_equipment_reload_tests.rs"]
mod reload;
#[path = "npc_switch_speed_tests.rs"]
mod speeds;
#[path = "npc_switch_stagger_tests.rs"]
mod stagger;
use crate::ai_host::{AiRun, AiSchedule};
use postretro_entities::components::wieldable_state::WieldableState;
use postretro_entities::data_descriptors::{MeshDescriptor, MountDescriptor};
use postretro_entities::{NpcEquipmentItems, NpcEquipmentSpawn, NpcEquipmentSwitchPhase};

const FIRST: &str = "equipment.rifle";
const NEXT: &str = "equipment.pistol";
const BUILTIN: &str = "equipment.cannon";

fn switch_graph(event: Option<&str>, automatic: bool) -> BehaviorGraphDescriptor {
    let action = event.map_or_else(
        || ActionVerb::wield(NEXT),
        |event| ActionVerb::wield_at(NEXT, event),
    );
    clip_graph(
        "idle",
        vec![
            ("idle", act("idle", None)),
            ("draw", act("draw", Some(action))),
        ],
        if automatic {
            vec![(
                "idle",
                vec![edge(
                    "draw",
                    IrNode::Const {
                        value: IrValue::Bool(true),
                    },
                )],
            )]
        } else {
            vec![]
        },
        vec![],
    )
}

fn switch_scene(
    graph: &BehaviorGraphDescriptor,
    events: &[(&'static str, f32)],
    lower: u32,
    raise: u32,
    builtin: bool,
) -> (Scene, EntityId) {
    let mut scene = Scene::new(vec![one_shot("draw", 1.0, events)]);
    let mut weapons: Vec<_> = [FIRST, NEXT]
        .into_iter()
        .chain(builtin.then_some(BUILTIN))
        .map(|name| projectile_weapon_descriptor(name, 20.0, 1.0, 100.0))
        .collect();
    for descriptor in &mut weapons {
        let weapon = descriptor.weapon.as_mut().unwrap();
        weapon.lower_ms = lower;
        weapon.raise_ms = raise;
        weapon.resource = Some(serde_json::from_value(serde_json::json!({"kind":"cell","capacity":100,"costPerShot":10,"regenPerSecond":60,"regenDelayMs":0})).unwrap());
    }
    let carried: Vec<String> = weapons
        .iter()
        .map(|weapon| weapon.canonical_name.clone().unwrap())
        .collect();
    let mut owner = projectile_weapon_descriptor(CLASS, 20.0, 1.0, 100.0);
    owner.weapon = None;
    owner.behavior = Some(graph.clone());
    owner.equipment = Some(vec![
        serde_json::from_value(serde_json::json!({"set":{"name":"kit","weapons":carried}}))
            .unwrap(),
    ]);
    owner.mesh = Some(MeshDescriptor {
        model: RIG_MODEL.into(),
        attachments: Default::default(),
        shadow_only: false,
        shadow_bias_scale: 1.0,
        animations: Default::default(),
        default_state: None,
        locomotion: None,
        mounts: builtin.then(|| {
            vec![MountDescriptor {
                item: BUILTIN.into(),
                attachments: None,
                holstered: None,
                muzzle_socket: Some("tip".into()),
            }]
        }),
        glow: None,
    });
    weapons.push(owner);
    scene.descriptors = weapons;
    let enemy = scene.spawn(0, graph, "idle");
    scene
        .reg
        .install_npc_equipment(
            enemy,
            NpcEquipmentItems {
                carried_weapons: carried,
                wielded_weapon: Some(FIRST.into()),
                ..Default::default()
            },
            NpcEquipmentSpawn {
                draw_seed: 1,
                key: None,
                spawner: None,
            },
        )
        .unwrap();
    (scene, enemy)
}

fn hand(scene: &Scene, enemy: EntityId) -> &str {
    scene
        .reg
        .npc_equipment(enemy)
        .unwrap()
        .items()
        .wielded_weapon
        .as_deref()
        .unwrap()
}
fn phase(scene: &Scene, enemy: EntityId) -> Option<NpcEquipmentSwitchPhase> {
    scene
        .reg
        .npc_equipment(enemy)
        .unwrap()
        .switch()
        .map(|switch| switch.phase)
}
fn seed_resources(scene: &mut Scene, enemy: EntityId, charge: f32, recovery: f32) {
    for name in [FIRST, NEXT] {
        let weapon = scene
            .runtime
            .weapons
            .weapon_mut(enemy, name)
            .expect("carried weapon installed even without any attack naming it");
        weapon.cell.as_mut().unwrap().charge = charge;
        weapon.cooldown_remaining_ms = recovery;
    }
}
fn charge(scene: &Scene, enemy: EntityId, name: &str) -> f32 {
    scene
        .runtime
        .weapons
        .weapon(enemy, name)
        .unwrap()
        .cell
        .unwrap()
        .charge
}
fn recovery(scene: &Scene, enemy: EntityId, name: &str) -> f32 {
    scene
        .runtime
        .weapons
        .weapon(enemy, name)
        .unwrap()
        .cooldown_remaining_ms
}
fn tick_run(scene: &mut Scene, run: AiRun) -> AiTickResult {
    let schedule = |_| run;
    run_ai_tick_with_navigation_and_impact(
        &mut scene.reg,
        &mut scene.runtime,
        DT,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &scene.descriptors,
            descriptor_generation: 0,
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: Some(&scene.clips),
            schedule: AiSchedule::scheduled(&schedule),
            cpu: None,
        },
        |_| {},
    )
}

#[test]
fn npc_equipment_runtime_clip_changes_hand_at_event_and_raises_after_swap() {
    for (event, swap_tick) in [(0.0, 0), (0.1, 6)] {
        let graph = switch_graph(Some("drawn"), true);
        let (mut scene, enemy) = switch_scene(&graph, &[("drawn", event)], 50, 50, false);
        for tick in 0..=swap_tick + 4 {
            scene.tick();
            assert_eq!(
                hand(&scene, enemy),
                if tick < swap_tick { FIRST } else { NEXT },
                "event={event}, tick={tick}"
            );
            assert_eq!(
                phase(&scene, enemy),
                if tick < swap_tick {
                    Some(NpcEquipmentSwitchPhase::Lowering)
                } else if tick < swap_tick + 3 {
                    Some(NpcEquipmentSwitchPhase::Raising)
                } else {
                    None
                },
                "event={event}, tick={tick}"
            );
            if tick >= swap_tick {
                assert!(
                    scene
                        .reg
                        .npc_equipment(enemy)
                        .unwrap()
                        .switch_target()
                        .is_none()
                );
            }
        }
    }
}

#[test]
fn npc_equipment_runtime_missing_swap_graph_and_timer_requests_count_start_tick_once() {
    // The start tick advances the lower: 50 ms (three ticks) swaps on tick 2.
    // The swap tick never advances the raise, so even a zero raise ends on the
    // tick after its swap.
    for (lower, raise, swap, ready) in [(0, 0, 0, 1), (50, 100, 2, 8), (100, 50, 5, 8)] {
        let graph = switch_graph(None, true);
        let (mut graph_scene, graph_actor) = switch_scene(&graph, &[], lower, raise, false);
        let (mut timer_scene, timer_actor) = switch_scene(&graph, &[], lower, raise, false);
        assert!(
            timer_scene
                .reg
                .begin_npc_equipment_switch(timer_actor, NEXT, None)
        );
        for tick in 0..15 {
            graph_scene.tick();
            timer_scene.tick();
            assert_eq!(
                hand(&graph_scene, graph_actor),
                hand(&timer_scene, timer_actor),
                "{lower}/{raise} tick {tick}"
            );
            assert_eq!(
                phase(&graph_scene, graph_actor),
                phase(&timer_scene, timer_actor),
                "{lower}/{raise} tick {tick}"
            );
            assert_eq!(
                hand(&graph_scene, graph_actor),
                if tick < swap { FIRST } else { NEXT },
                "{lower}/{raise} tick {tick}"
            );
            assert_eq!(
                phase(&graph_scene, graph_actor),
                if tick < swap {
                    Some(NpcEquipmentSwitchPhase::Lowering)
                } else if tick < ready {
                    Some(NpcEquipmentSwitchPhase::Raising)
                } else {
                    None
                },
                "{lower}/{raise} tick {tick}"
            );
        }
    }
}

/// Re-read every weapon from its authored form without the switch durations.
fn omit_switch_durations(scene: &mut Scene) {
    for weapon in scene
        .descriptors
        .iter_mut()
        .filter_map(|descriptor| descriptor.weapon.as_mut())
    {
        let mut authored = serde_json::to_value(&*weapon).unwrap();
        for field in ["lowerMs", "raiseMs"] {
            authored.as_object_mut().unwrap().remove(field).unwrap();
        }
        *weapon = serde_json::from_value(authored).unwrap();
    }
}

#[test]
fn npc_equipment_runtime_omitted_durations_take_the_defaults_and_authored_zero_stays_instant() {
    // 150 ms is 9 ticks, the start tick included; 200 ms is 12 from the next.
    // An instant switch swaps on its start tick and is ready on the one after.
    for (omitted, swap, ready) in [(true, 8, 20), (false, 0, 1)] {
        let graph = switch_graph(None, true);
        let (mut scene, enemy) = switch_scene(&graph, &[], 0, 0, false);
        if omitted {
            omit_switch_durations(&mut scene);
        }
        for tick in 0..ready + 3 {
            scene.tick();
            assert_eq!(
                (hand(&scene, enemy), phase(&scene, enemy)),
                if tick < swap {
                    (FIRST, Some(NpcEquipmentSwitchPhase::Lowering))
                } else if tick < ready {
                    (NEXT, Some(NpcEquipmentSwitchPhase::Raising))
                } else {
                    (NEXT, None)
                },
                "omitted={omitted} tick {tick}"
            );
        }
    }
}

#[test]
fn npc_equipment_runtime_reenter_same_owner_after_lower_expiry_uses_timer_not_old_event() {
    let graph = switch_graph(Some("drawn"), true);
    let (mut scene, enemy) = switch_scene(&graph, &[("drawn", 0.8)], 50, 50, false);
    for _ in 0..6 {
        scene.tick();
    }
    assert_eq!(
        hand(&scene, enemy),
        FIRST,
        "the owned event keeps the expired lower waiting"
    );
    assert!(
        scene
            .reg
            .npc_equipment(enemy)
            .unwrap()
            .switch()
            .unwrap()
            .source
            .is_some()
    );
    scene.enter(enemy, "idle");
    scene.enter(enemy, "draw");
    assert_eq!(scene.state(enemy), "draw");
    scene.tick();
    assert_eq!(
        hand(&scene, enemy),
        NEXT,
        "entry depth invalidates even an identical final owner path"
    );
    assert!(
        scene
            .reg
            .npc_equipment(enemy)
            .unwrap()
            .switch()
            .unwrap()
            .source
            .is_none()
    );
    for _ in 0..55 {
        scene.tick();
    }
    assert_eq!(hand(&scene, enemy), NEXT);
    assert_eq!(
        phase(&scene, enemy),
        None,
        "neither reentry nor old event restarts the completed switch"
    );
}

// A knockback launch hands a clip-owned swap to the lower's timer for the
// rest of the switch, though the NPC stays in `draw` (pin E-22). The 100 ms
// lower expires on tick 5; `drawn` sits at 0.8 s. Regression: the launch
// cleared nothing, so the expired lower waited on the clip.
#[test]
fn npc_equipment_runtime_launch_mid_lower_swaps_on_lower_timer_and_landing_keeps_timer() {
    // (launched, landed): no launch; a landing before the lower expires; a
    // body airborne past it, its knockback spent by drag on tick 3.
    for (launch, land) in [(None, None), (Some(2), Some(4)), (Some(2), Some(30))] {
        let graph = switch_graph(Some("drawn"), true);
        let (mut scene, enemy) = switch_scene(&graph, &[("drawn", 0.8)], 100, 50, false);
        for tick in 0..40 {
            if Some(tick) == launch {
                scene.set_agent(enemy, |agent| {
                    agent.knockback_velocity = Vec3::new(2.0, 0.0, 0.0);
                    agent.ground = postretro_foundation::GroundRef::Airborne;
                });
            }
            if launch.is_some() && tick == 3 {
                scene.set_agent(enemy, |agent| agent.knockback_velocity = Vec3::ZERO);
            }
            if Some(tick) == land {
                scene.set_agent(enemy, |agent| {
                    agent.ground = postretro_foundation::GroundRef::World;
                });
            }
            scene.tick();
            assert_eq!(scene.state(enemy), "draw", "{launch:?}: tick {tick}");
            let source = scene
                .reg
                .npc_equipment(enemy)
                .unwrap()
                .switch()
                .and_then(|switch| switch.source.as_ref())
                .is_some();
            if launch.is_none() {
                assert_eq!(hand(&scene, enemy), FIRST, "tick {tick}: the clip owns");
                assert!(source, "tick {tick}: fixture: the clip owns the swap");
                continue;
            }
            assert_eq!(
                source,
                tick < 2,
                "{launch:?}/{land:?}: tick {tick}: the launch retires the clip owner"
            );
            assert_eq!(
                hand(&scene, enemy),
                if tick < 5 { FIRST } else { NEXT },
                "{launch:?}/{land:?}: tick {tick}: the lower's timer swaps"
            );
            if tick == 5 {
                assert_eq!(phase(&scene, enemy), Some(NpcEquipmentSwitchPhase::Raising));
            }
        }
        if launch.is_some() {
            assert_eq!(phase(&scene, enemy), None, "the raise ends; never lowered");
        }
    }
}

// A release whose attack a switch makes unavailable has struck nothing when
// its moment passes on a non-decide. The next decide leaves it, and the whiff
// starts the attack's cooldown as a hit would (entity_model.md §7c, Release
// exit). Fails on code that spares an unavailable release its whiff cooldown.
#[test]
fn npc_equipment_runtime_release_whiffed_while_switching_starts_cooldown_when_left() {
    const RELEASE: &str = "release";
    let mut exit = edge(
        "retreat",
        IrNode::Const {
            value: IrValue::Bool(true),
        },
    );
    exit.after_moment = true;
    let graph = clip_graph(
        "idle",
        vec![
            ("idle", act("idle", None)),
            ("fire", act("draw", Some(timed(RELEASE, "hit")))),
            ("retreat", act("idle", None)),
        ],
        vec![("fire", vec![exit])],
        vec![(
            RELEASE,
            AttackParams {
                weapon: Some(FIRST.to_string()),
                ..contact_attack(1000.0)
            },
        )],
    );
    let (mut scene, enemy) = switch_scene(&graph, &[("hit", 0.3)], 50, 50, false);
    scene.enter(enemy, "fire");
    tick_run(&mut scene, AiRun::Run);
    assert_eq!(scene.state(enemy), "fire");
    assert!(scene.reg.begin_npc_equipment_switch(enemy, NEXT, None));
    // `hit` at 0.3 s passes about 18 ticks in, all of them non-decides.
    for tick in 1..=40 {
        tick_run(&mut scene, AiRun::RunDormant { decide: false });
        assert_eq!(
            scene.state(enemy),
            "fire",
            "tick {tick}: waits for a decide"
        );
    }
    let brain = scene.brain(enemy);
    assert!(
        brain.clip_clock.release_resolved,
        "fixture: the moment passed with the attack unavailable"
    );
    assert!(!brain.attack_cooldown_remaining_ms.contains_key(RELEASE));
    tick_run(&mut scene, AiRun::RunDormant { decide: true });
    assert_eq!(scene.state(enemy), "retreat");
    assert!(
        scene
            .brain(enemy)
            .attack_cooldown_remaining_ms
            .get(RELEASE)
            .is_some_and(|remaining| *remaining > 0.0),
        "the whiff starts the cooldown"
    );
}

// Regression: leaving the old draw erased an accepted third weapon's new clip owner.
#[test]
fn npc_equipment_runtime_graph_retarget_keeps_new_clip_owner_and_captured_lower() {
    for lower in [200, 0] {
        let mut graph = switch_graph(Some("drawn"), true);
        graph.envelope.activities.insert(
            "draw_c".into(),
            act("draw_c", Some(ActionVerb::wield_at(BUILTIN, "drawn_c"))),
        );
        graph
            .envelope
            .transitions
            .insert("draw".into(), vec![edge("draw_c", after_ms(100.0))]);
        let (mut scene, enemy) = switch_scene(&graph, &[("drawn", 0.8)], lower, 100, true);
        // This rig holds the third weapon in hand, rather than building it in.
        scene
            .descriptors
            .last_mut()
            .unwrap()
            .mesh
            .as_mut()
            .unwrap()
            .mounts = None;
        let (mesh, clips, clip_tables) = rig(vec![
            one_shot("draw", 1.0, &[("drawn", 0.8)]),
            one_shot("draw_c", 1.0, &[("drawn_c", 0.5)]),
        ]);
        scene.reg.set_component(enemy, mesh).unwrap();
        scene.clips = clips;
        scene.clip_tables = clip_tables;

        scene.tick();
        assert_eq!(scene.state(enemy), "draw");
        assert_eq!(hand(&scene, enemy), FIRST);
        let switch = scene.reg.npc_equipment(enemy).unwrap().switch().unwrap();
        assert_eq!(switch.target.as_deref(), Some(NEXT));
        assert_eq!(switch.source.as_ref().unwrap().event, "drawn");

        let mut retargeted = false;
        for _ in 0..20 {
            let before = scene
                .runtime
                .weapons
                .weapon(enemy, FIRST)
                .unwrap()
                .state_remaining_ms;
            scene.tick();
            assert_eq!(hand(&scene, enemy), FIRST, "lower={lower}");
            if scene.state(enemy) != "draw_c" {
                continue;
            }
            retargeted = true;
            let switch = scene.reg.npc_equipment(enemy).unwrap().switch().unwrap();
            assert_eq!(switch.target.as_deref(), Some(BUILTIN));
            assert_eq!(switch.phase, NpcEquipmentSwitchPhase::Lowering);
            let owner = switch
                .source
                .as_ref()
                .expect("the accepted draw owns its pending event");
            assert_eq!(owner.depth, 0);
            assert_eq!(owner.event, "drawn_c");
            assert!(owner.explicit);
            let outgoing = scene.runtime.weapons.weapon(enemy, FIRST).unwrap();
            assert_eq!(outgoing.state, WieldableState::Lowering);
            assert_eq!(outgoing.state_total_ms, lower);
            if lower == 0 {
                assert_eq!(outgoing.state_remaining_ms, 0);
            } else {
                assert!(before > 0, "the retarget occurs during the captured lower");
                let advanced = before as f32 - outgoing.state_remaining_ms as f32;
                assert!(
                    (advanced - DT * 1000.0).abs() < 1.0,
                    "retarget advances the captured lower once, without restarting it"
                );
            }
            break;
        }
        assert!(
            retargeted,
            "the real graph row must enter the third weapon's draw"
        );

        let mut parked = false;
        for tick in 1..=30 {
            assert!(scene.tick().projectile_spawns.is_empty());
            assert_eq!(scene.state(enemy), "draw_c");
            assert!(
                (scene.brain(enemy).clip_clock.time - f64::from(tick as f32 * DT)).abs() < 1e-6,
                "the new draw's clock starts on its entry"
            );
            assert_eq!(hand(&scene, enemy), if tick < 30 { FIRST } else { BUILTIN });
            if tick < 30 {
                let switch = scene.reg.npc_equipment(enemy).unwrap().switch().unwrap();
                assert_eq!(switch.target.as_deref(), Some(BUILTIN));
                assert_eq!(switch.source.as_ref().unwrap().event, "drawn_c");
                let outgoing = scene.runtime.weapons.weapon(enemy, FIRST).unwrap();
                parked |= outgoing.state_remaining_ms == 0;
                assert_eq!(outgoing.state, WieldableState::Lowering);
            }
        }
        assert!(
            parked,
            "the hand waits past lower expiry for the new clip event"
        );
        assert_eq!(phase(&scene, enemy), Some(NpcEquipmentSwitchPhase::Raising));
        let incoming = scene.runtime.weapons.weapon(enemy, BUILTIN).unwrap();
        assert_eq!(incoming.state, WieldableState::Raising);
        assert_eq!(incoming.state_total_ms, 100);
        assert_eq!(
            incoming.state_remaining_ms, 100,
            "the swap starts a full unadvanced raise"
        );
        for tick in 1..=6 {
            scene.tick();
            assert_eq!(hand(&scene, enemy), BUILTIN);
            assert_eq!(
                phase(&scene, enemy),
                if tick < 6 {
                    Some(NpcEquipmentSwitchPhase::Raising)
                } else {
                    None
                }
            );
        }
    }
}

#[test]
fn npc_equipment_runtime_builtin_fires_while_other_hand_is_lowering() {
    let mut graph = switch_graph(Some("drawn"), true);
    graph
        .envelope
        .activities
        .insert("cannon".into(), act("idle", Some(untimed("cannon"))));
    graph
        .envelope
        .transitions
        .insert("draw".into(), vec![edge("cannon", after_ms(50.0))]);
    graph.attacks.insert(
        "cannon".into(),
        serde_json::from_value(serde_json::json!({"weapon":BUILTIN})).unwrap(),
    );
    let (mut scene, enemy) = switch_scene(&graph, &[("drawn", 0.8)], 1000, 100, true);
    let mut fired = None;
    for tick in 0..10 {
        if !scene.tick().projectile_spawns.is_empty() {
            fired = Some(tick);
            break;
        }
    }
    assert!(
        fired.is_some(),
        "a built-in remains fireable during another weapon's switch"
    );
    assert_eq!(scene.state(enemy), "cannon");
    assert_eq!(hand(&scene, enemy), FIRST);
    assert_eq!(
        phase(&scene, enemy),
        Some(NpcEquipmentSwitchPhase::Lowering)
    );
    assert_eq!(
        scene.runtime.weapons.weapon(enemy, FIRST).unwrap().state,
        WieldableState::Lowering
    );
    assert_eq!(charge(&scene, enemy, BUILTIN), 90.0);
}

#[test]
fn npc_equipment_runtime_skipped_tier_advances_switch_and_passive_without_recovery_catchup() {
    let graph = switch_graph(None, false);
    let (mut scene, enemy) = switch_scene(&graph, &[], 50, 50, false);
    scene.tick();
    seed_resources(&mut scene, enemy, 5.0, 1000.0);
    assert!(scene.reg.begin_npc_equipment_switch(enemy, NEXT, None));
    for _ in 0..3 {
        tick_run(&mut scene, AiRun::Skip);
    }
    assert_eq!(hand(&scene, enemy), NEXT);
    assert_eq!(phase(&scene, enemy), Some(NpcEquipmentSwitchPhase::Raising));
    assert!((recovery(&scene, enemy, FIRST) - 950.0).abs() < 0.01);
    assert_eq!(
        recovery(&scene, enemy, NEXT),
        1000.0,
        "holstered recovery froze before the hand swap"
    );
    for _ in 0..3 {
        tick_run(&mut scene, AiRun::Skip);
    }
    assert_eq!(phase(&scene, enemy), None);
    assert!((charge(&scene, enemy, FIRST) - 11.0).abs() < 0.01);
    assert!((charge(&scene, enemy, NEXT) - 11.0).abs() < 0.01);
    assert!((recovery(&scene, enemy, NEXT) - 950.0).abs() < 0.01);
    let before = recovery(&scene, enemy, NEXT);
    tick_run(&mut scene, AiRun::RunDormant { decide: true });
    assert!(
        (recovery(&scene, enemy, NEXT) - (before - DT * 1000.0)).abs() < 0.01,
        "next run decrements recovery once, without skipped-tick catchup"
    );
    assert!(
        (recovery(&scene, enemy, FIRST) - 950.0).abs() < 0.01,
        "now-holstered recovery stays frozen"
    );
}

fn life_states() -> postretro_entities::LifeStatesDescriptor {
    use postretro_entities::{NpcBody, NpcLifeStateProfile};
    postretro_entities::LifeStatesDescriptor {
        initial: "living".into(),
        states: BTreeMap::new(),
        rejoin: BTreeMap::new(),
        npc_states: std::sync::Arc::new(BTreeMap::from([
            ("living".into(), NpcLifeStateProfile::default()),
            (
                "down".into(),
                NpcLifeStateProfile {
                    body: NpcBody::Down,
                    ..Default::default()
                },
            ),
            (
                "corpse".into(),
                NpcLifeStateProfile {
                    body: NpcBody::Corpse,
                    ..Default::default()
                },
            ),
        ])),
        state_ids: std::sync::Arc::new(BTreeMap::from([
            ("living".into(), 0),
            ("down".into(), 1),
            ("corpse".into(), 2),
        ])),
        table_revision: 1,
    }
}

#[test]
fn npc_equipment_runtime_held_down_and_delayed_down_keep_resources_raise_resets_after_real_sweep() {
    let graph = switch_graph(None, false);
    let (mut scene, enemy) = switch_scene(&graph, &[], 50, 50, false);
    scene
        .reg
        .bind_npc_life_states(enemy, Some(&life_states()), None);
    scene.tick();
    seed_resources(&mut scene, enemy, 5.0, 1000.0);
    let mut health = scene
        .reg
        .get_component::<HealthComponent>(enemy)
        .unwrap()
        .clone();
    health.current = 0.0;
    scene.reg.set_component(enemy, health).unwrap();
    assert!(scene.reg.begin_npc_equipment_switch(enemy, NEXT, None));
    let holder = pick_up(&mut scene, enemy);
    // 50 ms is three ticks: the swap and the raise's end land on the same
    // ticks as an uninterrupted switch.
    for tick in 1..=3 {
        scene.tick();
        assert_eq!(
            hand(&scene, enemy),
            if tick < 3 { FIRST } else { NEXT },
            "tick {tick}: the lower completes while held and living at zero HP"
        );
    }
    assert!(scene.reg.enter_npc_life_state(enemy, "down"));
    for tick in 1..=3 {
        scene.tick();
        assert_eq!(
            phase(&scene, enemy),
            if tick < 3 {
                Some(NpcEquipmentSwitchPhase::Raising)
            } else {
                None
            },
            "tick {tick} after the swap: the raise completes while down and held"
        );
    }
    assert!(charge(&scene, enemy, FIRST) > 5.0 && charge(&scene, enemy, FIRST) < 100.0);
    assert!(charge(&scene, enemy, NEXT) > 5.0 && charge(&scene, enemy, NEXT) < 100.0);
    assert!(recovery(&scene, enemy, NEXT) < 1000.0 && recovery(&scene, enemy, NEXT) > 0.0);
    drop_from(&mut scene, enemy, holder);
    resolve_dropped(&mut scene, enemy);
    assert!(scene.reg.enter_npc_life_state(enemy, "living"));
    scene.tick();
    assert!(
        charge(&scene, enemy, NEXT) < 100.0,
        "revival from down does not refresh weapons"
    );
    let old_epoch = scene.reg.npc_equipment(enemy).unwrap().life_revision();
    assert!(scene.reg.enter_npc_life_state(enemy, "corpse"));
    crate::scripting_systems::health::sweep_deaths_for_test(&mut scene.reg);
    assert!(scene.reg.npc_death_has_settled(enemy));
    assert!(scene.reg.enter_npc_life_state(enemy, "living"));
    assert!(!scene.reg.npc_death_has_settled(enemy));
    assert_ne!(
        scene.reg.npc_equipment(enemy).unwrap().life_revision(),
        old_epoch
    );
    let mut health = scene
        .reg
        .get_component::<HealthComponent>(enemy)
        .unwrap()
        .clone();
    health.current = 50.0;
    scene.reg.set_component(enemy, health).unwrap();
    scene.tick();
    assert_eq!(hand(&scene, enemy), NEXT, "corpse raise preserves the hand");
    for name in [FIRST, NEXT] {
        assert_eq!(
            charge(&scene, enemy, name),
            100.0,
            "settle and raise between AI calls refreshes resources"
        );
        assert_eq!(recovery(&scene, enemy, name), 0.0);
    }
}

// A corpse entered and left before any death sweep never settled, so the
// controller keeps its weapons and the running switch. Fails on code that
// resets weapons on any corpse exit: the reset drops the switch and the next
// AI sync replaces the seeded charge and recovery with fresh weapons.
#[test]
fn npc_equipment_runtime_unsettled_corpse_exit_before_sweep_keeps_switch_and_weapon_state() {
    for exit in ["living", "down"] {
        let graph = switch_graph(None, false);
        let (mut scene, enemy) = switch_scene(&graph, &[], 50, 50, false);
        scene
            .reg
            .bind_npc_life_states(enemy, Some(&life_states()), None);
        scene.tick();
        seed_resources(&mut scene, enemy, 5.0, 1000.0);
        assert!(scene.reg.begin_npc_equipment_switch(enemy, NEXT, None));
        scene.tick();
        assert_eq!(
            phase(&scene, enemy),
            Some(NpcEquipmentSwitchPhase::Lowering)
        );
        let epoch = scene.reg.npc_equipment(enemy).unwrap().life_revision();
        assert!(scene.reg.enter_npc_life_state(enemy, "corpse"));
        assert!(scene.reg.enter_npc_life_state(enemy, exit));
        assert!(!scene.reg.npc_death_has_settled(enemy));
        assert_eq!(
            scene.reg.npc_equipment(enemy).unwrap().life_revision(),
            epoch,
            "exit={exit}: no settled death, no weapon reset"
        );
        scene.tick();
        assert_eq!(
            phase(&scene, enemy),
            Some(NpcEquipmentSwitchPhase::Lowering),
            "exit={exit}: the switch keeps running"
        );
        for name in [FIRST, NEXT] {
            assert!(
                (5.0..100.0).contains(&charge(&scene, enemy, name)),
                "exit={exit}: {name} keeps its seeded charge, not a fresh 100"
            );
            assert!(
                recovery(&scene, enemy, name) > 0.0,
                "exit={exit}: {name} keeps its owed recovery"
            );
        }
        scene.tick();
        assert_eq!(hand(&scene, enemy), NEXT, "exit={exit}: the swap lands");
    }
}

/// `draw` (wield `NEXT`) and `draw_c` (wield `BUILTIN`) share the one-shot
/// `draw` state, whose `drawn` event at 0.1 s swaps on tick 6. A row enters
/// `draw_c` from `draw` after `row_ms`. Lowers take 50 ms, raises 100 ms.
fn shared_draw_scene(row_ms: f32) -> (Scene, EntityId) {
    let mut graph = switch_graph(Some("drawn"), true);
    graph.envelope.activities.insert(
        "draw_c".into(),
        act("draw", Some(ActionVerb::wield_at(BUILTIN, "drawn"))),
    );
    graph
        .envelope
        .transitions
        .insert("draw".into(), vec![edge("draw_c", after_ms(row_ms))]);
    let (mut scene, enemy) = switch_scene(&graph, &[("drawn", 0.1)], 50, 100, true);
    // This rig holds the third weapon in hand, rather than building it in.
    scene
        .descriptors
        .last_mut()
        .unwrap()
        .mesh
        .as_mut()
        .unwrap()
        .mounts = None;
    (scene, enemy)
}

/// Tick until the row enters `draw_c`, asserting it was taken with `NEXT` in
/// hand and the switch in `taken_in`.
fn enter_shared_draw(
    scene: &mut Scene,
    enemy: EntityId,
    taken_in: Option<NpcEquipmentSwitchPhase>,
) {
    for _ in 0..30 {
        let before = (hand(scene, enemy).to_owned(), phase(scene, enemy));
        scene.tick();
        if scene.state(enemy) == "draw_c" {
            assert_eq!(
                before,
                (NEXT.to_owned(), taken_in),
                "fixture: the pose the row leaves"
            );
            return;
        }
    }
    panic!("the real graph row must enter the second wield");
}

/// From the tick `draw_c` is entered: `NEXT` lowers for its full 50 ms, the
/// hand swaps on the tick that lower expires, then `BUILTIN` raises in full.
fn assert_shared_draw_swaps_on_lower_timer(scene: &mut Scene, enemy: EntityId) {
    let brain = scene.brain(enemy);
    assert_eq!(brain.clip_clock.state.as_deref(), Some("draw"));
    assert!(
        brain.clip_clock.time > 0.1,
        "fixture: the entry continued the shared clip past its event"
    );
    let switch = scene.reg.npc_equipment(enemy).unwrap().switch().unwrap();
    assert_eq!(switch.target.as_deref(), Some(BUILTIN));
    assert_eq!(switch.phase, NpcEquipmentSwitchPhase::Lowering);
    assert!(
        switch.source.is_none(),
        "a clip already past its event cannot own the swap"
    );
    let outgoing = scene.runtime.weapons.weapon(enemy, NEXT).unwrap();
    assert_eq!(outgoing.state, WieldableState::Lowering);
    assert_eq!(outgoing.state_total_ms, 50, "a full lower of the hand");

    let mut swapped = false;
    for _ in 0..10 {
        let before = scene
            .runtime
            .weapons
            .weapon(enemy, NEXT)
            .unwrap()
            .state_remaining_ms;
        scene.tick();
        assert_eq!(scene.state(enemy), "draw_c");
        if hand(scene, enemy) == BUILTIN {
            assert!(
                (before as f32) < DT * 1000.0 + 1.0,
                "the swap lands on the lower's last tick, not before"
            );
            swapped = true;
            break;
        }
        let outgoing = scene.runtime.weapons.weapon(enemy, NEXT).unwrap();
        assert_eq!(outgoing.state, WieldableState::Lowering);
        assert!(
            outgoing.state_remaining_ms > 0,
            "an expired lower never parks on a past clip event"
        );
    }
    assert!(swapped, "the lower's timer ends the lower");
    assert_eq!(phase(scene, enemy), Some(NpcEquipmentSwitchPhase::Raising));
    let incoming = scene.runtime.weapons.weapon(enemy, BUILTIN).unwrap();
    assert_eq!(incoming.state, WieldableState::Raising);
    assert_eq!(incoming.state_total_ms, 100);
    assert_eq!(
        incoming.state_remaining_ms, 100,
        "the swap starts a full unadvanced raise"
    );
    // 100 ms of 1/60 s ticks: the raise ends on the sixth.
    for tick in 1..=6 {
        scene.tick();
        assert_eq!(scene.state(enemy), "draw_c");
        assert_eq!(hand(scene, enemy), BUILTIN);
        assert_eq!(
            phase(scene, enemy),
            if tick < 6 {
                Some(NpcEquipmentSwitchPhase::Raising)
            } else {
                None
            }
        );
    }
    assert_eq!(
        scene.runtime.weapons.weapon(enemy, BUILTIN).unwrap().state,
        WieldableState::Idle,
        "the NPC is not left lowered"
    );
}

// Regression: a wield entered on a shared one-shot already past its event
// read `Pending` forever, so the expired lower never swapped and the NPC
// stayed lowered.
#[test]
fn npc_equipment_runtime_shared_one_shot_wield_after_raise_swaps_on_lower_timer() {
    // `drawn` swaps on tick 6 and the 100 ms raise ends on tick 12, before the
    // 250 ms row.
    let (mut scene, enemy) = shared_draw_scene(250.0);
    enter_shared_draw(&mut scene, enemy, None);
    assert_shared_draw_swaps_on_lower_timer(&mut scene, enemy);
}

#[test]
fn npc_equipment_runtime_shared_one_shot_wield_retarget_mid_raise_swaps_on_lower_timer() {
    // `drawn` swaps on tick 6 and `NEXT` raises through tick 12; the 150 ms
    // row lands inside that raise.
    let (mut scene, enemy) = shared_draw_scene(150.0);
    enter_shared_draw(&mut scene, enemy, Some(NpcEquipmentSwitchPhase::Raising));
    assert_shared_draw_swaps_on_lower_timer(&mut scene, enemy);
}
