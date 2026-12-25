// Equipment queue through complete fixed ticks, model binding and real impacts.
use super::*;
use crate::sim::*;
use glam::{Mat4, Vec3};
use postretro_entities::components::agent::AgentComponent;
use postretro_entities::components::mesh::{AttachmentBinding, MeshComponent};
use postretro_entities::data_descriptors::{MeshDescriptor, MountDescriptor};
use postretro_entities::{
    BlockPolicy, KinematicMoverComponent, KinematicMoverConfig, KinematicMoverMode, MoverCommand,
    Transform,
};
use postretro_model::gltf_loader::SocketBinding;
use std::sync::Arc;

#[allow(clippy::too_many_arguments)]
fn full_tick(
    registry: Rc<RefCell<EntityRegistry>>,
    descriptors: &[EntityTypeDescriptor],
    world: &CollisionWorld,
    clips: &HitZoneStore,
    colliders: &[crate::collision::moving::MoverCollider],
    movers: &mut MoverTickStateTable,
    ingest: impl FnMut(
        &mut EntityRegistry,
        &crate::collision::moving::CombinedCollisionWorld<'_>,
        &mut dyn FnMut(&mut EntityRegistry),
    ),
    impact: impl FnMut(&mut EntityRegistry),
) {
    simulate_tick_with_presentation_aim(
        registry,
        world,
        clips,
        None,
        EnvironmentView::level_only(0.0),
        false,
        0.0,
        (0.0, 0.0),
        &mut ProgressTracker::new(),
        |_, _, _, _| AiTickResult {
            events: Vec::new(),
            projectile_spawns: Vec::new(),
        },
        colliders,
        movers,
        &[],
        &crate::sim::tests::sim_command(false, false),
        |_| PostMovementCommand {
            aim_origin: Vec3::ZERO,
            aim_direction: Vec3::NEG_Z,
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
        ingest,
        impact,
        TimingGate::OFF,
    );
}
fn pools(registry: &EntityRegistry, id: EntityId) -> (f32, f32, f32) {
    let layer = &registry
        .get_component::<DefenseLayersComponent>(id)
        .unwrap()
        .layers[0];
    (
        registry
            .get_component::<HealthComponent>(id)
            .unwrap()
            .current,
        layer.capacity,
        layer.value,
    )
}
fn hit(registry: &mut EntityRegistry, id: EntityId, amount: f32) {
    postretro_entities::components::health::apply_damage_with_context(
        registry,
        id,
        &postretro_foundation::DamagePayload {
            amount,
            ..Default::default()
        },
        postretro_entities::components::health::DamageContext::new(
            "equipment-earliest-hit",
            postretro_entities::components::health::DamageProducer::InTick,
        ),
    );
}
fn rigid_model(sockets: &[&str]) -> crate::scripting_systems::hit_zones::ModelHitZones {
    crate::scripting_systems::hit_zones::ModelHitZones::for_test(
        Arc::new(postretro_model::skeleton::Skeleton::default()),
        Arc::new(Vec::new()),
        Vec::new(),
        sockets
            .iter()
            .map(|name| (name.to_string(), SocketBinding::RigidRest(Mat4::IDENTITY)))
            .collect(),
        None,
        Vec::new(),
        Arc::new(postretro_model::pose_modifier::PoseModifierStack::default()),
    )
}
fn rig_mount(item: &str, socket: &str, model: &str) -> MountDescriptor {
    MountDescriptor {
        item: item.into(),
        attachments: Some(HashMap::from([(socket.into(), model.into())])),
        holstered: None,
        muzzle_socket: None,
    }
}
fn attachments(registry: &EntityRegistry, id: EntityId) -> Vec<(String, String)> {
    let mesh = registry.get_component::<MeshComponent>(id).unwrap();
    assert!(
        mesh.attachments
            .iter()
            .all(|entry| matches!(entry.binding, AttachmentBinding::Rigid(_))),
        "shared dirty drain resolves CPU bindings"
    );
    mesh.attachments
        .iter()
        .map(|entry| (entry.socket.clone(), entry.model.clone()))
        .collect()
}

#[test]
fn npc_equipment_queue_mixed_rigs_bind_their_own_models_and_remove_old_gear() {
    let (_, mut descriptors, _) = fixture();
    descriptors[0].mesh = Some(MeshDescriptor {
        model: "body_a.gltf".into(),
        attachments: Default::default(),
        shadow_only: false,
        shadow_bias_scale: 1.0,
        animations: Default::default(),
        default_state: None,
        locomotion: None,
        mounts: Some(vec![
            rig_mount("rifle", "hand", "rifle_a.gltf"),
            rig_mount("visor", "head", "visor_a.gltf"),
        ]),
        glow: None,
    });
    let shared_set = &mut descriptors[0]
        .equipment
        .as_mut()
        .unwrap()
        .iter_mut()
        .find(|entry| entry.set.name == "both")
        .unwrap()
        .set;
    shared_set.weapons = vec!["rifle".into()];
    shared_set.wield = Some("rifle".into());
    let mut second = descriptors[0].clone();
    second.canonical_name = Some("ally".into());
    second.mesh.as_mut().unwrap().model = "body_b.gltf".into();
    second.mesh.as_mut().unwrap().mounts = Some(vec![
        rig_mount("rifle", "hand", "rifle_b.gltf"),
        rig_mount("visor", "head", "visor_b.gltf"),
    ]);
    descriptors.push(second);
    let mut registry = EntityRegistry::new();
    // Spawn on a set without the rifle so the equip adds the rifle in hand and
    // each rig's rifle model comes from the equip's rebind, not from spawn.
    let first = spawn(&mut registry, &descriptors, "pistol");
    let placement = placement(
        "ally",
        &[("equipment", "pistol"), ("enabled_on_spawn", "true")],
    );
    let second = materialize_equipment_fixture(
        &mut registry,
        descriptors.last().unwrap(),
        &placement,
        &resolved_weapon_names(&descriptors),
    );
    let mut clips = HitZoneStore::new();
    for model in ["body_a.gltf", "body_b.gltf"] {
        clips.insert_for_test(
            postretro_model::ModelHandle::from(model),
            rigid_model(&["hand", "head"]),
        );
    }
    for model in [
        "rifle_a.gltf",
        "rifle_b.gltf",
        "visor_a.gltf",
        "visor_b.gltf",
    ] {
        clips.insert_for_test(postretro_model::ModelHandle::from(model), rigid_model(&[]));
    }
    for id in [first, second] {
        equip(&mut registry, id, "both");
    }
    let registry = Rc::new(RefCell::new(registry));
    let tables = crate::scripting_systems::mesh_anim::MeshClipTables::default();
    for (set, has_visor) in [("both", true), ("rifle", false)] {
        if !has_visor {
            for id in [first, second] {
                equip(&mut registry.borrow_mut(), id, set);
            }
        }
        full_tick(
            registry.clone(),
            &descriptors,
            &CollisionWorld::new(),
            &clips,
            &[],
            &mut MoverTickStateTable::default(),
            |_, _, _| {},
            |_| {},
        );
        crate::scripting::builtins::npc_mounts::drain_equipment_changes(
            &mut registry.borrow_mut(),
            &descriptors,
            &tables,
            &clips,
        );
        let mut registry = registry.borrow_mut();
        for (id, suffix) in [(first, "a"), (second, "b")] {
            let mut expected = vec![("hand".to_string(), format!("rifle_{suffix}.gltf"))];
            if has_visor {
                expected.push(("head".to_string(), format!("visor_{suffix}.gltf")));
            }
            assert_eq!(attachments(&registry, id), expected, "{suffix} {set}");
            assert_eq!(
                registry
                    .npc_equipment(id)
                    .unwrap()
                    .items()
                    .worn_gear
                    .is_empty(),
                !has_visor
            );
        }
        assert!(registry.take_npc_equipment_mount_changes().is_empty());
    }
}

#[test]
fn npc_equipment_queue_wield_step_naming_a_builtin_weapon_marks_priority_and_starts_nothing() {
    let (_, mut descriptors, _) = fixture();
    descriptors[0].mesh = Some(MeshDescriptor {
        model: "body_a.gltf".into(),
        attachments: Default::default(),
        shadow_only: false,
        shadow_bias_scale: 1.0,
        animations: Default::default(),
        default_state: None,
        locomotion: None,
        mounts: Some(vec![MountDescriptor {
            item: "plasma".into(),
            attachments: None,
            holstered: None,
            muzzle_socket: Some("muzzle".into()),
        }]),
        glow: None,
    });
    assert!(
        descriptors[0]
            .mesh
            .as_ref()
            .unwrap()
            .is_builtin_weapon("plasma")
    );
    let mut registry = EntityRegistry::new();
    let id = spawn(&mut registry, &descriptors, "both");
    assert_eq!(hand(&registry, id), "pistol");
    wield(&mut registry, id, "plasma");
    apply_requests(&mut registry, &descriptors);
    // The step still wins the tick (it names a carried weapon), but a built-in
    // weapon never occupies the hand, so no switch and no operation start.
    let equipment = registry.npc_equipment(id).unwrap();
    assert_eq!(equipment.script_applied_tick(), Some(registry.host_tick()));
    assert!(!equipment.switching());
    assert_eq!(hand(&registry, id), "pistol");
    assert!(registry.take_npc_weapon_operations(id).is_empty());
}

#[test]
fn npc_equipment_queue_earliest_ready_hit_uses_new_stack_after_deferred_health() {
    let (registry, descriptors, id) = fixture();
    let registry = Rc::new(RefCell::new(registry));
    let mut movers = MoverTickStateTable::default();
    let mut tick = 0;
    let mut seen = Vec::new();
    for _ in 0..2 {
        full_tick(
            registry.clone(),
            &descriptors,
            &CollisionWorld::new(),
            &HitZoneStore::new(),
            &[],
            &mut movers,
            |registry, _, _| {
                if tick == 0 {
                    equip(registry, id, "both");
                    crate::impact_effects::set_health(registry, id, 70.0, Some(0.0));
                    assert_eq!(
                        pools(registry, id),
                        (100.0, 10.0, 10.0),
                        "queued commands cannot affect the reaction tick"
                    );
                } else {
                    assert_eq!(
                        pools(registry, id),
                        (70.0, 40.0, 40.0),
                        "deferred absolute health resolved before the earliest ready-hit stage, equipment already applied"
                    );
                }
                hit(registry, id, 20.0);
                seen.push(pools(registry, id));
            },
            |_| {},
        );
        tick += 1;
    }
    assert_eq!(
        seen,
        [(90.0, 10.0, 0.0), (70.0, 40.0, 20.0)],
        "the reaction tick hits the old stack and the next tick the new one"
    );
}

#[test]
fn npc_equipment_queue_actual_mover_crush_uses_new_layers_on_the_apply_tick() {
    use crate::collision::moving::MoverCollider;
    let (mut registry, descriptors, id) = fixture();
    let mut agent = AgentComponent::new(0.4, 2.4, 0.3, 4.0);
    agent.ground = postretro_foundation::GroundRef::World;
    registry.set_component(id, agent).unwrap();
    registry
        .set_component(
            id,
            Transform {
                position: Vec3::new(
                    -0.6 + crate::collision::SKIN_DISTANCE,
                    1.2 + crate::collision::SKIN_DISTANCE,
                    0.0,
                ),
                ..Default::default()
            },
        )
        .unwrap();
    let world = CollisionWorld::from_triangles_for_test(
        vec![
            Vec3::new(-10.0, 0.0, -10.0),
            Vec3::new(10.0, 0.0, -10.0),
            Vec3::new(10.0, 0.0, 10.0),
            Vec3::new(-10.0, 0.0, 10.0),
            Vec3::new(-1.0, 0.0, -3.0),
            Vec3::new(-1.0, 3.0, -3.0),
            Vec3::new(-1.0, 3.0, 3.0),
            Vec3::new(-1.0, 0.0, 3.0),
        ],
        vec![[0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7]],
    );
    let collider = MoverCollider::from_local_triangles(
        1,
        &[
            Vec3::new(0.0, 0.0, -1.5),
            Vec3::new(0.0, 3.0, -1.5),
            Vec3::new(0.0, 3.0, 1.5),
            Vec3::new(0.0, 0.0, 1.5),
        ],
        &[[0, 1, 2], [0, 2, 3]],
    )
    .unwrap();
    let door = registry.spawn(Transform {
        position: Vec3::new(3.0, 0.0, 0.0),
        ..Default::default()
    });
    let mut mover = KinematicMoverComponent::new(
        1,
        KinematicMoverConfig {
            waypoints: vec![Vec3::new(3.0, 0.0, 0.0), Vec3::new(-1.0, 0.0, 0.0)],
            waypoint_names: vec!["open".into(), "closed".into()],
            speed_mps: 2.0,
            wait_ms: 0.0,
            mode: KinematicMoverMode::Once,
            started: false,
            spin_axis: Vec3::ZERO,
            initial_spin_rate_rad_s: 0.0,
            spin_accel_rad_s2: 0.0,
            carry_yaw: false,
        },
    );
    mover.block_policy = BlockPolicy::Crush;
    mover.crush_damage = 15.0;
    mover.crush_interval_ms = 0.0;
    crate::kinematic_mover::apply_mover_command(&mut mover, &MoverCommand::Start);
    registry.set_component(door, mover).unwrap();
    let registry = Rc::new(RefCell::new(registry));
    let mut movers = MoverTickStateTable::default();
    let mut impacts = Vec::new();
    for _ in 0..180 {
        full_tick(
            registry.clone(),
            &descriptors,
            &world,
            &HitZoneStore::new(),
            std::slice::from_ref(&collider),
            &mut movers,
            |_, _, _| {},
            |registry| {
                let tick = registry.host_tick();
                // This callback also flushes impact policy phases without a
                // hit. Only mover.crush can damage this isolated fixture.
                let hit_now = registry
                    .get_component::<DefenseLayersComponent>(id)
                    .is_ok_and(|layers| layers.last_hit_tick == Some(tick));
                if !hit_now
                    || impacts
                        .last()
                        .is_some_and(|(seen_tick, _)| *seen_tick == tick)
                {
                    return;
                }
                if impacts.is_empty() {
                    equip(registry, id, "both");
                }
                impacts.push((tick, pools(registry, id)));
            },
        );
        if impacts.len() >= 2 {
            break;
        }
    }
    assert!(
        impacts.len() >= 2,
        "fixture must produce two actual mover.crush impacts: {impacts:?}"
    );
    assert_eq!(
        impacts[0].1,
        (95.0, 10.0, 0.0),
        "first crush drains pre-equip armor"
    );
    assert_eq!(
        impacts[1].0,
        impacts[0].0 + 1,
        "next crush occurs on equip apply tick"
    );
    assert_eq!(
        impacts[1].1,
        (95.0, 40.0, 25.0),
        "mover.crush drains only the new stack"
    );
}
