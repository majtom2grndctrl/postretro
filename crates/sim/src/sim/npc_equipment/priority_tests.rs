// Actual fixed-tick queue → AI decision boundary, with a control that proves
// the wield row would otherwise enter.
use super::*;
use crate::sim::*;
use postretro_entities::components::brain::BrainComponent;

#[test]
fn npc_equipment_queue_noop_script_wield_skips_graph_row_on_the_apply_tick() {
    for script in [false, true] {
        let (_, mut descriptors, _) = fixture();
        descriptors[0].behavior = Some(
            serde_json::from_value(json!({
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
            }))
            .unwrap(),
        );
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
            postretro_ai::test_tick_runner!(&mut ai),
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
            &descriptors,
            0,
            &FactionRegistry::default(),
            &RefCell::new(FactionSentimentState::default()),
            None,
            &HashMap::new(),
            &HashMap::new(),
            None,
            |_, _, _| {},
            |_| {},
            TimingGate::OFF,
        );
        let registry = registry.borrow();
        let brain = registry.get_component::<BrainComponent>(id).unwrap();
        assert_eq!(
            brain.state_name(),
            Some(if script { "fallback" } else { "draw" })
        );
        if script {
            assert_eq!(hand(&registry, id), "rifle");
            assert!(!registry.npc_equipment(id).unwrap().switching());
            assert_eq!(
                registry.npc_equipment(id).unwrap().script_applied_tick(),
                Some(registry.host_tick())
            );
        } else {
            assert!(
                hand(&registry, id) == "pistol"
                    || registry.npc_equipment(id).unwrap().switch_target() == Some("pistol")
            );
        }
    }
}
