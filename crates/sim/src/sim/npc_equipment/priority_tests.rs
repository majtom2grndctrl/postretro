// Queue apply → AI decide and switch-timing proofs: the script step wins the
// apply tick (each with a no-step control that proves the graph row would
// otherwise enter), plus the retarget lower/raise tick matrix and the
// zero-lower two-step case.
use super::*;
use crate::sim::*;
use postretro_entities::components::brain::BrainComponent;

#[test]
fn npc_equipment_queue_noop_script_wield_skips_graph_row_on_the_apply_tick() {
    for (script, nested) in [(false, false), (true, false), (false, true), (true, true)] {
        let (_, mut descriptors, _) = fixture();
        let mut graph = json!({
            "initial":"idle","moveSpeed":1,
            "activities":{
                "idle":{"animation":"idle","motion":"hold"},
                "draw":{"animation":"draw","motion":"hold","action":{"wield":"pistol"}},
                "fallback":{"animation":"idle","motion":"hold"}
            },
            "transitions":{"idle":[
                {"to":"draw","when":{"op":"const","value":true}},
                {"to":"fallback","when":{"op":"const","value":true}}
            ]}
        });
        if nested {
            let draw = graph["activities"]
                .as_object_mut()
                .unwrap()
                .remove("draw")
                .unwrap();
            graph["activities"]["compound"] = json!({"layers":{"offense":{
                "initial":"draw","activities":{"draw":draw},"transitions":{}
            }}});
            graph["transitions"]["idle"][0]["to"] = json!("compound");
        }
        descriptors[0].behavior = Some(serde_json::from_value(graph).unwrap());
        for weapon in descriptors.iter_mut().filter_map(|d| d.weapon.as_mut()) {
            weapon.lower_ms = 0;
            weapon.raise_ms = 0;
        }
        descriptors[0]
            .equipment
            .as_mut()
            .unwrap()
            .iter_mut()
            .find(|entry| entry.set.name == "both")
            .unwrap()
            .set
            .wield = Some("rifle".into());
        let mut registry = EntityRegistry::new();
        let id = spawn(&mut registry, &descriptors, "both");
        if script {
            wield(&mut registry, id, "rifle");
        }
        let registry = Rc::new(RefCell::new(registry));
        let mut ai = postretro_ai::AiRuntime::deciding_every_tick();
        tick(registry.clone(), &descriptors, &mut ai);
        let registry = registry.borrow();
        let brain = registry.get_component::<BrainComponent>(id).unwrap();
        assert_eq!(
            brain.state_name(),
            Some(if script {
                "fallback"
            } else if nested {
                "compound"
            } else {
                "draw"
            })
        );
        if script {
            assert_eq!(hand(&registry, id), "rifle");
            assert!(!registry.npc_equipment(id).unwrap().switching());
            assert_eq!(
                registry.npc_equipment(id).unwrap().script_applied_tick(),
                Some(registry.host_tick())
            );
        } else {
            // `lower_ms` is 0 here, so the graph's wield swaps on its start tick.
            assert_eq!(hand(&registry, id), "pistol");
        }
    }
}

fn tick(
    registry: Rc<RefCell<EntityRegistry>>,
    descriptors: &[EntityTypeDescriptor],
    ai: &mut postretro_ai::AiRuntime,
) {
    simulate_tick_with_presentation_aim(
        registry.clone(),
        &CollisionWorld::new(),
        &HitZoneStore::default(),
        None,
        EnvironmentView::level_only(0.0),
        false,
        0.0,
        (0.0, 0.0),
        &mut ProgressTracker::new(),
        postretro_ai::test_tick_runner!(ai),
        &[],
        &mut MoverTickStateTable::default(),
        &[],
        &crate::sim::tests::sim_command(false, false),
        |_| PostMovementCommand {
            aim_origin: glam::Vec3::ZERO,
            aim_direction: glam::Vec3::NEG_Z,
        },
        1.0 / 60.0,
        &mut TouchSystem::default(),
        &mut assist::AssistState::default(),
        descriptors,
        0,
        &FactionRegistry::default(),
        &RefCell::new(FactionSentimentState::default()),
        &Default::default(),
        None,
        &HashMap::new(),
        &HashMap::new(),
        None,
        |_, _, _| {},
        |_| {},
        TimingGate::OFF,
    );
}

fn idle_graph() -> postretro_foundation::BehaviorGraphDescriptor {
    serde_json::from_value(json!({"initial":"idle","moveSpeed":1,
        "activities":{"idle":{"animation":"idle","motion":"hold"}},"transitions":{}}))
    .unwrap()
}
fn matrix_scene(
    graph: postretro_foundation::BehaviorGraphDescriptor,
    lower: u32,
    raise: u32,
) -> (
    Rc<RefCell<EntityRegistry>>,
    Vec<EntityTypeDescriptor>,
    EntityId,
    postretro_ai::AiRuntime,
) {
    let (_, mut descriptors, _) = fixture();
    descriptors[0].behavior = Some(std::sync::Arc::new(graph));
    descriptors[0]
        .equipment
        .as_mut()
        .unwrap()
        .iter_mut()
        .find(|entry| entry.set.name == "both")
        .unwrap()
        .set
        .wield = Some("rifle".into());
    for descriptor in &mut descriptors {
        if let Some(weapon) = descriptor.weapon.as_mut() {
            weapon.lower_ms = lower;
            weapon.raise_ms = raise;
        }
    }
    let mut registry = EntityRegistry::new();
    let id = spawn(&mut registry, &descriptors, "both");
    (
        Rc::new(RefCell::new(registry)),
        descriptors,
        id,
        postretro_ai::AiRuntime::deciding_every_tick(),
    )
}

#[test]
fn npc_equipment_queue_script_priority_covers_start_target_noop_equip_and_skipped_subjects() {
    for case in [
        "start",
        "hand-noop",
        "target-noop",
        "equip",
        "uncarried",
        "missing-set",
    ] {
        let graph_weapon = if case == "target-noop" {
            "plasma"
        } else {
            "pistol"
        };
        let graph = serde_json::from_value(json!({"initial":"idle","moveSpeed":1,
            "activities":{"idle":{"animation":"idle","motion":"hold"},
                "draw":{"animation":"draw","motion":"hold","action":{"wield":graph_weapon}},
                "fallback":{"animation":"idle","motion":"hold"}},
            "transitions":{"idle":[{"to":"draw","when":{"op":"const","value":true}},
                {"to":"fallback","when":{"op":"const","value":true}}]}}))
        .unwrap();
        let (registry, mut descriptors, id, mut ai) = matrix_scene(graph, 1000, 1000);
        if case == "uncarried" {
            let mut spare = descriptors[1].clone();
            spare.canonical_name = Some("spare".into());
            descriptors.push(spare);
        }
        {
            let mut registry = registry.borrow_mut();
            match case {
                "start" => wield(&mut registry, id, "plasma"),
                "hand-noop" => wield(&mut registry, id, "rifle"),
                "target-noop" => {
                    registry.begin_npc_equipment_switch(id, "pistol", None);
                    wield(&mut registry, id, "pistol");
                }
                "equip" => equip(&mut registry, id, "both"),
                "uncarried" => wield(&mut registry, id, "spare"),
                "missing-set" => equip(&mut registry, id, "absent"),
                _ => unreachable!(),
            }
        }
        tick(registry.clone(), &descriptors, &mut ai);
        let registry = registry.borrow();
        let applied = !matches!(case, "uncarried" | "missing-set");
        assert_eq!(
            registry
                .get_component::<BrainComponent>(id)
                .unwrap()
                .state_name(),
            Some(if applied { "fallback" } else { "draw" }),
            "{case}"
        );
        assert_eq!(
            registry
                .npc_equipment(id)
                .unwrap()
                .script_applied_tick()
                .is_some(),
            applied,
            "{case}"
        );
        let expected = match case {
            "start" => Some("plasma"),
            "target-noop" => Some("pistol"),
            "uncarried" | "missing-set" => Some("pistol"),
            _ => None,
        };
        assert_eq!(
            registry.npc_equipment(id).unwrap().switch_target(),
            expected,
            "{case}"
        );
        assert_eq!(hand(&registry, id), "rifle");
    }
}

#[test]
fn npc_equipment_queue_retarget_lower_and_raise_follow_player_request_ticks() {
    use postretro_entities::NpcEquipmentSwitchPhase;
    for (phase, requested) in [
        ("lower", "rifle"),
        ("lower", "pistol"),
        ("lower", "plasma"),
        ("raise", "rifle"),
        ("raise", "pistol"),
        ("raise", "plasma"),
    ] {
        let (registry, descriptors, id, mut ai) = matrix_scene(idle_graph(), 50, 100);
        wield(&mut registry.borrow_mut(), id, "pistol");
        let before = if phase == "lower" { 1 } else { 3 };
        for _ in 0..before {
            tick(registry.clone(), &descriptors, &mut ai);
        }
        assert_eq!(
            registry
                .borrow()
                .npc_equipment(id)
                .unwrap()
                .switch()
                .unwrap()
                .phase,
            if phase == "lower" {
                NpcEquipmentSwitchPhase::Lowering
            } else {
                NpcEquipmentSwitchPhase::Raising
            }
        );
        wield(&mut registry.borrow_mut(), id, requested);
        let final_hand = if phase == "lower" && requested == "plasma" {
            "plasma"
        } else if phase == "raise" && requested != "pistol" {
            requested
        } else {
            "pistol"
        };
        let swap_tick = if phase == "raise" && requested != "pistol" {
            6
        } else {
            3
        };
        let ready_tick = swap_tick + 6;
        for current in before + 1..=ready_tick {
            tick(registry.clone(), &descriptors, &mut ai);
            let registry = registry.borrow();
            let equipment = registry.npc_equipment(id).unwrap();
            let expected_hand = if current < swap_tick {
                if phase == "raise" { "pistol" } else { "rifle" }
            } else {
                final_hand
            };
            assert_eq!(
                hand(&registry, id),
                expected_hand,
                "{phase}/{requested} tick{current}"
            );
            assert_eq!(
                equipment.switching(),
                current < ready_tick,
                "{phase}/{requested} ready tick{current}"
            );
        }
    }
}

#[test]
fn npc_equipment_queue_two_steps_zero_lower_never_swap_before_later_step() {
    for lower in [0, 50] {
        for second in ["plasma", "rifle", "equip"] {
            let (registry, descriptors, id, mut ai) = matrix_scene(idle_graph(), lower, 100);
            {
                let mut registry = registry.borrow_mut();
                wield(&mut registry, id, "pistol");
                if second == "equip" {
                    equip(&mut registry, id, "both");
                } else {
                    wield(&mut registry, id, second);
                }
            }
            tick(registry.clone(), &descriptors, &mut ai);
            let registry = registry.borrow();
            let equipment = registry.npc_equipment(id).unwrap();
            if second == "equip" {
                assert_eq!(hand(&registry, id), "rifle");
                assert!(!equipment.switching());
            } else {
                let target = if second == "plasma" {
                    "plasma"
                } else {
                    "pistol"
                };
                assert_eq!(
                    hand(&registry, id),
                    if lower == 0 { target } else { "rifle" }
                );
                assert_eq!(
                    equipment.switch_target(),
                    if lower == 0 { None } else { Some(target) }
                );
                assert!(equipment.switching());
            }
        }
    }
}

#[test]
fn npc_equipment_queue_script_priority_survives_a_graph_started_switch_and_equip_cancellation() {
    for (case, script) in [
        ("retarget", false),
        ("retarget", true),
        ("target-noop", false),
        ("target-noop", true),
        ("equip", false),
        ("equip", true),
    ] {
        // `again` names a weapon the graph would switch to, never the running
        // target: a row naming the target is skipped as a no-op on its own,
        // which would hide whether the step displaced it.
        let next = "plasma";
        let graph = serde_json::from_value(json!({"initial":"idle","moveSpeed":1,
            "activities":{"idle":{"animation":"idle","motion":"hold"},
                "draw":{"animation":"draw","motion":"hold","action":{"wield":"pistol"}},
                "again":{"animation":"draw","motion":"hold","action":{"wield":next}},
                "fallback":{"animation":"idle","motion":"hold"}},
            "transitions":{"idle":[{"to":"draw","when":{"op":"const","value":true}}],
                "draw":[{"to":"again","when":{"op":"const","value":true}},
                    {"to":"fallback","when":{"op":"const","value":true}}]}}))
        .unwrap();
        let (registry, descriptors, id, mut ai) = matrix_scene(graph, 1000, 1000);
        tick(registry.clone(), &descriptors, &mut ai);
        assert_eq!(
            registry
                .borrow()
                .get_component::<BrainComponent>(id)
                .unwrap()
                .state_name(),
            Some("draw")
        );
        assert_eq!(
            registry.borrow().npc_equipment(id).unwrap().switch_target(),
            Some("pistol")
        );
        if script {
            let mut registry = registry.borrow_mut();
            match case {
                "retarget" => wield(&mut registry, id, "plasma"),
                "target-noop" => wield(&mut registry, id, "pistol"),
                "equip" => equip(&mut registry, id, "both"),
                _ => unreachable!(),
            }
        }
        tick(registry.clone(), &descriptors, &mut ai);
        let registry = registry.borrow();
        if !script {
            // Control: without the step the graph's own `again` row is entered,
            // so the script case below shows the step displacing it.
            assert_eq!(
                registry
                    .get_component::<BrainComponent>(id)
                    .unwrap()
                    .state_name(),
                Some("again"),
                "{case}: control enters the graph row"
            );
            continue;
        }
        assert_eq!(
            registry
                .get_component::<BrainComponent>(id)
                .unwrap()
                .state_name(),
            Some("fallback"),
            "{case}: the step wins the apply tick and the next row runs"
        );
        assert_eq!(
            registry.npc_equipment(id).unwrap().switch_target(),
            match case {
                "retarget" => Some("plasma"),
                "target-noop" => Some("pistol"),
                _ => None,
            },
            "{case}"
        );
        assert_eq!(hand(&registry, id), "rifle");
    }
}
