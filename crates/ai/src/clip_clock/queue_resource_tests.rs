// Queued NPC equipment requests through the real fixed tick. A trigger-bound
// `equipNpc` queues before AI; after-AI requests model the post-AI reaction sources.
// See: context/lib/scripting.md §12
use super::*;

#[path = "queue_stage_timing_tests.rs"]
mod stage_timing;

#[path = "strike_tick_tests.rs"]
mod strike_tick;
use crate::scripting_systems::trigger_volume_bridge::TriggerVolumeBridge;
use crate::sim::{PostMovementCommand, SimCommand, TickEvents, TriggerTickContext};
use postretro_entities::data_descriptors::{
    GroupKind, NamedReaction, PrimitiveDescriptor, ReactionDescriptor,
};
use postretro_entities::data_registry::DataRegistry;
use postretro_entities::{
    NpcEquipmentRequest, NpcEquipmentRequestKind, SlotTable, TriggerActivation, TriggerCommand,
    TriggerFireMode, TriggerVolumeComponent,
};
use postretro_sim::trigger_bindings::TriggerBindingTable;
use postretro_sim::trigger_system::TriggerSystem;
use serde_json::json;

fn equip(enemy: EntityId, set: &str) -> NpcEquipmentRequest {
    NpcEquipmentRequest {
        subjects: vec![enemy],
        kind: NpcEquipmentRequestKind::Equip { set: set.into() },
    }
}
fn wield(enemy: EntityId, weapon: &str) -> NpcEquipmentRequest {
    NpcEquipmentRequest {
        subjects: vec![enemy],
        kind: NpcEquipmentRequestKind::Wield {
            weapon: weapon.into(),
        },
    }
}

fn command() -> SimCommand {
    SimCommand {
        quick_button: Default::default(),
        input_tick: 0,
        assist_held: false,
        attack_mode_selector: Default::default(),
        attack_mode_press: None,
        activation: Default::default(),
        secondary_button: crate::weapon::FireButtonState {
            pressed: false,
            active: false,
        },
        movement: MovementInput {
            wish_dir: Vec2::ZERO,
            jump_pressed: false,
            dash_pressed: false,
            running: false,
            crouch_intent: false,
            facing_yaw: 0.0,
            facing_pitch: 0.0,
            use_pressed: false,
            drop_pressed: false,
            trade_pressed: false,
        },
        fire_button: crate::weapon::FireButtonState {
            pressed: false,
            active: false,
        },
        reload: false,
        firing_slot: 0,
        select_slot: None,
        use_pressed: false,
        drop_pressed: false,
        trade_pressed: false,
    }
}

pub(super) fn full_tick(scene: &mut Scene, after_ai: Vec<NpcEquipmentRequest>) -> TickEvents {
    full_tick_with_after_ai_effect(scene, after_ai, |_| {})
}

fn full_tick_with_after_ai_effect(
    scene: &mut Scene,
    after_ai: Vec<NpcEquipmentRequest>,
    effect: impl FnMut(&mut EntityRegistry),
) -> TickEvents {
    full_tick_with_trigger(scene, None, after_ai, effect)
}

fn full_tick_with_trigger(
    scene: &mut Scene,
    trigger: Option<&mut EquipTrigger>,
    mut after_ai: Vec<NpcEquipmentRequest>,
    mut effect: impl FnMut(&mut EntityRegistry),
) -> TickEvents {
    let registry = Rc::new(RefCell::new(std::mem::take(&mut scene.reg)));
    let before = registry.borrow().host_tick();
    let use_edges = HashMap::new();
    let trigger_context = trigger.map(|trigger| TriggerTickContext {
        teleporters: None,
        seams: None,
        item_points: None,
        system: &mut trigger.system,
        bridge: &trigger.bridge,
        bindings: &trigger.bindings,
        slot_table: trigger.slots.clone(),
        script_ctx: None,
        auto_close_timers: None,
        use_edges: &use_edges,
    });
    let events = crate::sim::simulate_tick_with_presentation_aim(
        registry.clone(),
        &CollisionWorld::new(),
        &scene.clips,
        None,
        postretro_collision::EnvironmentView::level_only(0.0),
        false,
        f64::from(before as u32) * f64::from(DT),
        (0.0, 0.0),
        &mut ProgressTracker::new(),
        |registry, dt, step, host| {
            let acting = matches!(step, crate::ai_host::AiStep::Act(_));
            let result = crate::run_ai_step(registry, &mut scene.runtime, dt, step, host);
            if !acting {
                return result;
            }
            for request in after_ai.drain(..) {
                registry.queue_npc_equipment_request(request);
            }
            effect(registry);
            result
        },
        &[],
        &mut MoverTickStateTable::default(),
        &[],
        &command(),
        |_| PostMovementCommand {
            aim_origin: Vec3::ZERO,
            aim_direction: Vec3::NEG_Z,
        },
        DT,
        &mut TouchSystem::default(),
        &mut Default::default(),
        &scene.descriptors,
        0,
        &FactionRegistry::default(),
        &RefCell::new(FactionSentimentState::default()),
        &Default::default(),
        None,
        &Default::default(),
        trigger_context,
        |_, _, _| {},
        |_| {},
        crate::sim::TimingGate::OFF,
    );
    scene.reg = Rc::try_unwrap(registry)
        .ok()
        .expect("tick releases registry clones")
        .into_inner();
    assert_eq!(scene.reg.host_tick(), before + 1);
    events
}

/// A touch volume whose Enter runs a bound `equipNpc` on the `squad` NPC group
/// in the trigger stage, before AI. It starts away from the scene's player.
struct EquipTrigger {
    volume: EntityId,
    system: TriggerSystem,
    bridge: TriggerVolumeBridge,
    bindings: TriggerBindingTable,
    slots: Rc<RefCell<SlotTable>>,
}

impl EquipTrigger {
    fn new(scene: &mut Scene, enemy: EntityId, set: &str) -> Self {
        scene.reg.set_tags(enemy, vec!["squad".into()]).unwrap();
        let volume = scene.reg.spawn(Transform::default());
        scene
            .reg
            .set_component(
                volume,
                TriggerVolumeComponent::new(
                    TriggerActivation::Touch,
                    String::new(),
                    "rearm".into(),
                    String::new(),
                    TriggerCommand::Start,
                    TriggerFireMode::Multiple,
                    0.0,
                    true,
                ),
            )
            .unwrap();
        let mut data = DataRegistry::new();
        data.reactions = vec![NamedReaction {
            name: "rearm".into(),
            unnamed: false,
            descriptor: ReactionDescriptor::Primitive(PrimitiveDescriptor {
                primitive: "equipNpc".into(),
                target: None,
                kind: Some(GroupKind::Npc),
                tag: Some("squad".into()),
                on_complete: None,
                args: json!({ "set": set }),
            }),
        }];
        let slots = SlotTable::new();
        let bindings = TriggerBindingTable::build(&scene.reg, &data, &slots);
        let mut bridge = TriggerVolumeBridge::new();
        bridge.insert_for_test(volume, Vec3::splat(1000.0), Vec3::splat(1004.0));
        Self {
            volume,
            system: TriggerSystem::default(),
            bridge,
            bindings,
            slots: Rc::new(RefCell::new(slots)),
        }
    }

    /// Move the volume onto the player, who enters it on the next tick.
    fn surround_player(&mut self, scene: &Scene) {
        let at = scene
            .reg
            .get_component::<Transform>(scene.pawn)
            .unwrap()
            .position;
        self.bridge
            .insert_for_test(self.volume, at - Vec3::splat(4.0), at + Vec3::splat(4.0));
    }
}

fn queued_scene(burst: bool) -> (Scene, EntityId) {
    let mut graph = switch_graph(None, false);
    if burst {
        graph
            .envelope
            .activities
            .insert("shoot".into(), act("idle", Some(untimed("burst"))));
        graph.envelope.transitions.insert(
            "idle".into(),
            vec![edge(
                "shoot",
                IrNode::Const {
                    value: IrValue::Bool(true),
                },
            )],
        );
        graph.attacks.insert(
            "burst".into(),
            serde_json::from_value(json!({"weapon":FIRST})).unwrap(),
        );
    }
    let (mut scene, enemy) = switch_scene(&graph, &[], 0, 0, false);
    for descriptor in &mut scene.descriptors {
        if let Some(weapon) = descriptor.weapon.as_mut() {
            weapon.ammo = Some(
                serde_json::from_value(json!({
                    "resource": { "kind": "resource", "name": "bullets" },
                    "magazine": 10,
                    "reserve": 0
                }))
                .unwrap(),
            );
            if descriptor.canonical_name.as_deref() == Some(FIRST) {
                weapon.primary = serde_json::from_value(json!({"trigger":"press","recoveryMs":1000,"steps":[
                    {"kind":"shot"},{"kind":"wait","durationMs":50},{"kind":"shot"},{"kind":"wait","durationMs":50},{"kind":"shot"}
                ]})).unwrap();
            }
        } else if descriptor.canonical_name.as_deref() == Some(CLASS) {
            descriptor.equipment.as_mut().unwrap().extend(
                serde_json::from_value::<
                    Vec<postretro_entities::data_descriptors::EquipmentEntryDescriptor>,
                >(json!([
                    {"set":{"name":"keep","weapons":[FIRST,NEXT],"gear":["visor"]}},
                    {"set":{"name":"drop","weapons":[NEXT]}},
                    {"set":{"name":"both","weapons":[FIRST,NEXT]}}
                ]))
                .unwrap(),
            );
        }
    }
    (scene, enemy)
}
fn magazine(scene: &Scene, enemy: EntityId, name: &str) -> u32 {
    scene.runtime.weapons.weapon(enemy, name).unwrap().magazine
}
fn burst_control() -> Vec<usize> {
    let (mut scene, enemy) = queued_scene(true);
    let mut shots = Vec::new();
    for tick in 0..12 {
        if !full_tick(&mut scene, vec![])
            .enemy_projectile_spawns
            .is_empty()
        {
            shots.push(tick);
        }
    }
    assert_eq!(
        shots.len(),
        3,
        "control must launch all three shots: {shots:?}"
    );
    assert_eq!(magazine(&scene, enemy, FIRST), 7);
    shots
}

#[test]
fn npc_equipment_queue_resources_kept_burst_continues_without_restarting_or_refilling() {
    let control = burst_control();
    let reaction = control[1];
    let (mut scene, enemy) = queued_scene(true);
    let mut shots = Vec::new();
    for tick in 0..12 {
        let requests = if tick == reaction {
            vec![equip(enemy, "keep")]
        } else {
            vec![]
        };
        if !full_tick(&mut scene, requests)
            .enemy_projectile_spawns
            .is_empty()
        {
            shots.push(tick);
        }
        if tick == reaction + 1 {
            assert_eq!(
                scene.reg.npc_equipment(enemy).unwrap().items().worn_gear,
                ["visor"]
            );
            assert_eq!(
                magazine(&scene, enemy, FIRST),
                8,
                "the kept burst's two paid shots survive equip"
            );
        }
    }
    assert_eq!(
        shots, control,
        "equipping a kept gun preserves its captured activation cursor"
    );
    assert_eq!(magazine(&scene, enemy, FIRST), 7);
    assert_eq!(hand(&scene, enemy), FIRST);
}

#[test]
fn npc_equipment_queue_resources_dropped_burst_fires_reaction_tick_but_never_apply_tick_onward() {
    let control = burst_control();
    let reaction = control[1];
    // The trigger stage runs before AI on the reaction tick; the other
    // reaction sources queue after it.
    for trigger_bound in [false, true] {
        let (mut scene, enemy) = queued_scene(true);
        let mut trigger = trigger_bound.then(|| EquipTrigger::new(&mut scene, enemy, "drop"));
        let mut shots = Vec::new();
        for tick in 0..12 {
            let mut after_ai = Vec::new();
            if tick == reaction {
                match trigger.as_mut() {
                    Some(trigger) => trigger.surround_player(&scene),
                    None => after_ai.push(equip(enemy, "drop")),
                }
            }
            let events = full_tick_with_trigger(&mut scene, trigger.as_mut(), after_ai, |_| {});
            if !events.enemy_projectile_spawns.is_empty() {
                shots.push(tick);
            }
            if tick == reaction {
                assert_eq!(
                    events.enemy_projectile_spawns.len(),
                    1,
                    "trigger_bound={trigger_bound}: a shot due on the reaction's own tick still fires"
                );
                assert_eq!(
                    hand(&scene, enemy),
                    FIRST,
                    "trigger_bound={trigger_bound}: the reaction only queues its replacement"
                );
            }
            if tick > reaction {
                assert!(
                    events.enemy_projectile_spawns.is_empty(),
                    "trigger_bound={trigger_bound}, tick {tick}"
                );
                assert!(scene.runtime.weapons.weapon(enemy, FIRST).is_none());
                assert_eq!(
                    hand(&scene, enemy),
                    NEXT,
                    "trigger_bound={trigger_bound}, tick {tick}: the queued equip applied"
                );
            }
        }
        assert_eq!(shots, control[..2], "trigger_bound={trigger_bound}");
        assert_eq!(magazine(&scene, enemy, NEXT), 10);
    }
}

#[test]
fn npc_equipment_queue_resources_ordered_remove_readd_resets_ammo_heat_and_recovery_not_kept_peer()
{
    for heat in [false, true] {
        let (mut scene, enemy) = queued_scene(false);
        if heat {
            let weapon = scene
                .descriptors
                .iter_mut()
                .find(|descriptor| descriptor.canonical_name.as_deref() == Some(FIRST))
                .unwrap()
                .weapon
                .as_mut()
                .unwrap();
            weapon.ammo = None;
            weapon.heat = Some(
                serde_json::from_value(json!({
                    "perShot": 10,
                    "overheatAt": 100,
                    "coolPerSecond": 10,
                    "coolDelayMs": 100000
                }))
                .unwrap(),
            );
        }
        full_tick(&mut scene, vec![]);
        let first = scene.runtime.weapons.weapon_mut(enemy, FIRST).unwrap();
        if heat {
            first.heat.as_mut().unwrap().heat = 60.0;
        } else {
            first.magazine = 3;
        }
        first.cooldown_remaining_ms = 700.0;
        let peer = scene.runtime.weapons.weapon_mut(enemy, NEXT).unwrap();
        peer.magazine = 4;
        peer.cooldown_remaining_ms = 500.0;
        let initial = scene
            .reg
            .npc_equipment(enemy)
            .unwrap()
            .items()
            .carried_weapons
            .clone();
        scene.reg.queue_npc_equipment_request(equip(enemy, "drop"));
        scene.reg.queue_npc_equipment_request(equip(enemy, "both"));
        full_tick(&mut scene, vec![]);
        assert_eq!(
            scene
                .reg
                .npc_equipment(enemy)
                .unwrap()
                .items()
                .carried_weapons,
            initial
        );
        assert_eq!(
            hand(&scene, enemy),
            NEXT,
            "the second equip keeps the hand the first equip established"
        );
        let first = scene.runtime.weapons.weapon(enemy, FIRST).unwrap();
        if heat {
            assert_eq!(first.heat.unwrap().heat, 0.0);
        } else {
            assert_eq!(first.magazine, 10);
        }
        assert_eq!(
            first.cooldown_remaining_ms, 0.0,
            "removed then added is a fresh private weapon even with an identical final list"
        );
        assert_eq!(
            magazine(&scene, enemy, NEXT),
            4,
            "the kept peer never refreshes"
        );
        assert!((recovery(&scene, enemy, NEXT) - (500.0 - DT * 1000.0)).abs() < 0.01);
    }
}

#[test]
fn npc_equipment_queue_resources_wield_then_equip_keeps_cancellation_and_owed_recovery() {
    let control = burst_control();
    let (mut scene, enemy) = queued_scene(true);
    full_tick(&mut scene, vec![wield(enemy, NEXT), equip(enemy, "both")]);
    assert_eq!(magazine(&scene, enemy, FIRST), 9);
    scene
        .runtime
        .weapons
        .weapon_mut(enemy, FIRST)
        .unwrap()
        .cooldown_remaining_ms = 500.0;
    for tick in 1..12 {
        assert!(
            full_tick(&mut scene, vec![])
                .enemy_projectile_spawns
                .is_empty(),
            "tick {tick}: the earlier lower cancels a running burst even when equip cancels the switch"
        );
        assert_eq!(hand(&scene, enemy), FIRST);
        assert_eq!(phase(&scene, enemy), None);
        assert_eq!(magazine(&scene, enemy, FIRST), 9);
        assert!(scene.runtime.weapons.executing_attack(enemy).is_none());
        if tick == 1 {
            assert!(
                (recovery(&scene, enemy, FIRST) - (500.0 - DT * 1000.0)).abs() < 0.01,
                "equip cannot erase owed recovery"
            );
            assert_eq!(
                scene.runtime.weapons.weapon(enemy, FIRST).unwrap().state,
                WieldableState::Idle
            );
        }
    }
    assert!(
        control.len() > 1,
        "control proves the cancelled activation owed later shots"
    );
}

#[test]
fn npc_equipment_queue_resources_kept_modal_weapon_preserves_mode_ammo_and_recovery_across_swaps() {
    let (mut scene, enemy) = queued_scene(false);
    let descriptor = scene
        .descriptors
        .iter_mut()
        .find(|descriptor| descriptor.canonical_name.as_deref() == Some(FIRST))
        .unwrap()
        .weapon
        .as_mut()
        .unwrap();
    descriptor.modes = serde_json::from_value(
        json!([{"name":"single","label":"SINGLE"},{"name":"alternate","label":"ALT"}]),
    )
    .unwrap();
    descriptor.default_mode = Some("alternate".into());
    full_tick(&mut scene, vec![]);
    assert_eq!(
        scene
            .runtime
            .weapons
            .weapon(enemy, FIRST)
            .unwrap()
            .applied_mode,
        Some(1)
    );
    let first = scene.runtime.weapons.weapon_mut(enemy, FIRST).unwrap();
    first.magazine = 3;
    first.cooldown_remaining_ms = 700.0;
    scene.reg.queue_npc_equipment_request(wield(enemy, NEXT));
    full_tick(&mut scene, vec![]);
    assert_eq!(hand(&scene, enemy), NEXT);
    assert_eq!(phase(&scene, enemy), Some(NpcEquipmentSwitchPhase::Raising));
    full_tick(&mut scene, vec![]);
    for _ in 0..3 {
        full_tick(&mut scene, vec![]);
    }
    let parked = recovery(&scene, enemy, FIRST);
    assert!(parked > 0.0);
    scene.reg.queue_npc_equipment_request(wield(enemy, FIRST));
    full_tick(&mut scene, vec![]);
    assert_eq!(hand(&scene, enemy), FIRST);
    assert!(
        (recovery(&scene, enemy, FIRST) - parked).abs() < 0.01,
        "recovery stays frozen through the return's swap tick"
    );
    scene.reg.queue_npc_equipment_request(equip(enemy, "keep"));
    full_tick(&mut scene, vec![]);
    assert_eq!(phase(&scene, enemy), None);
    assert_eq!(magazine(&scene, enemy, FIRST), 3);
    assert_eq!(
        scene
            .runtime
            .weapons
            .weapon(enemy, FIRST)
            .unwrap()
            .applied_mode,
        Some(1)
    );
    assert!((recovery(&scene, enemy, FIRST) - (parked - DT * 1000.0)).abs() < 0.01);
}
