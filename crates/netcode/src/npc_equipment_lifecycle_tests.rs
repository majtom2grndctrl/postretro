// Fixed ticks, real scheduler/lifecycle/TouchSystem, then the production wire and client composer.
// See: context/lib/entity_model.md §7c · context/lib/networking.md §Snapshot apply ordering
use super::*;
use crate::collision::CollisionWorld;
use crate::scripting_systems::hit_zones::ModelHitZones;
use glam::{Mat4, Quat, Vec2, Vec3};
use postretro_entities::components::{
    brain::{AlwaysActive, BrainComponent},
    health::HealthComponent,
    inventory::Inventory,
    projectile::ProjectileComponent,
};
use postretro_entities::{
    FactionRegistry, FactionSentimentState, LifeStatesDescriptor, NpcBody, NpcEquipmentRequest,
    NpcEquipmentRequestKind, NpcEquipmentSwitchPhase, NpcLifeStateProfile, Transform,
};
use postretro_model::{ModelHandle, gltf_loader::SocketBinding};
use postretro_scripting_core::reaction_dispatch::ProgressTracker;
use postretro_sim::ai_host::AiRun;
use postretro_sim::npc_perception::test_support::{Row, three_arenas};
use postretro_sim::npc_perception::{GhostLinkCells, NpcPerception};
use postretro_sim::npc_tiers::{NpcScheduler, NpcTier, ScheduleInput};
use postretro_sim::sim::touch::TouchSystem;
use postretro_sim::sim::{PostMovementCommand, SimCommand, simulate_tick_scheduled};
use std::{
    cell::RefCell,
    collections::{BTreeMap, HashMap},
    rc::Rc,
    sync::Arc,
};

const DT: f32 = 1.0 / 60.0;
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
        movement: crate::movement::MovementInput {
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
fn life_states() -> LifeStatesDescriptor {
    LifeStatesDescriptor {
        initial: "living".into(),
        states: BTreeMap::new(),
        rejoin: BTreeMap::new(),
        npc_states: Arc::new(BTreeMap::from([
            ("living".into(), NpcLifeStateProfile::default()),
            (
                "corpse".into(),
                NpcLifeStateProfile {
                    body: NpcBody::Corpse,
                    ..Default::default()
                },
            ),
        ])),
        state_ids: Arc::new(BTreeMap::from([("living".into(), 0), ("corpse".into(), 1)])),
        table_revision: 1,
    }
}
/// Sockets rest at chest height: a muzzle at the model's origin would sit in
/// the floor, which holds its shots.
fn rigid(sockets: &[&str]) -> ModelHitZones {
    let rest = Mat4::from_translation(Vec3::Y * 1.2);
    ModelHitZones::for_test(
        Arc::new(postretro_model::skeleton::Skeleton::default()),
        Arc::new(Vec::new()),
        Vec::new(),
        sockets
            .iter()
            .map(|name| (name.to_string(), SocketBinding::RigidRest(rest)))
            .collect(),
        None,
        Vec::new(),
        Arc::new(postretro_model::pose_modifier::PoseModifierStack::default()),
    )
}
fn settle_death(reg: &mut EntityRegistry, id: EntityId) {
    let mut health = reg.get_component::<HealthComponent>(id).unwrap().clone();
    health.current = 0.0;
    reg.set_component(id, health).unwrap();
    assert!(reg.enter_npc_life_state(id, "corpse"));
    assert!(
        !reg.npc_death_has_settled(id),
        "only the real end sweep settles death"
    );
}
struct FullSession {
    net: Session,
    runtime: postretro_ai::AiRuntime,
    scheduler: NpcScheduler,
    level: Row,
    pawn: EntityId,
    world: CollisionWorld,
    touch: TouchSystem,
    tick: u32,
    descriptor_generation: u64,
    ai_tick_ns: Option<Vec<u128>>,
    runs: Vec<(EntityId, AiRun)>,
    shots: Vec<(EntityId, String)>,
}
impl FullSession {
    fn new() -> Self {
        let mut net = Session::new();
        for d in &mut net.descriptors {
            if let Some(weapon) = d.weapon.as_mut() {
                *weapon =
                    super::super::tests::weapon(postretro_foundation::ResolutionMode::Projectile);
                weapon.lower_ms = 50;
                weapon.raise_ms = 100;
            }
            if d.behavior.is_some() {
                d.health = Some(serde_json::from_value(serde_json::json!({"max":100})).unwrap());
                d.life_states = Some(life_states());
                d.touchable = Some(
                    serde_json::from_value(serde_json::json!({"mode":"press","radius":0.6}))
                        .unwrap(),
                );
                d.behavior=Some(serde_json::from_value(serde_json::json!({"initial":"idle","moveSpeed":1,
                    "activities":{"idle":{"animation":"idle","motion":"hold"},"shoot":{"animation":"idle","motion":"hold","action":{"attack":"rifleShot"}}},
                    "transitions":{"idle":[{"to":"shoot","when":{"op":"const","value":true}}]},
                    "attacks":{"rifleShot":{"weapon":"rifle"}}})).unwrap());
                let mesh = d.mesh.as_mut().unwrap();
                mesh.attachments.clear();
                mesh.mounts
                    .as_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|entry| entry.item == "visor")
                    .unwrap()
                    .attachments = Some(HashMap::from([("head".into(), BACKPACK.into())]));
                d.equipment.as_mut().unwrap().push(serde_json::from_value(serde_json::json!({"set":{"name":"rifleOnly","weapons":["rifle"]},"weight":0})).unwrap());
            }
        }
        for model in [EXO_RIG, TROOPER_RIG] {
            net.store
                .insert_for_test(ModelHandle::from(model), rigid(&["hand_r", "back", "head"]));
        }
        for model in [
            RIFLE_EXO,
            RIFLE_TROOPER,
            PISTOL_EXO,
            PISTOL_TROOPER,
            SLING,
            BACKPACK,
        ] {
            net.store
                .insert_for_test(ModelHandle::from(model), rigid(&[]));
        }
        let pawn = net.host.spawn(Transform {
            position: Vec3::new(7.0, 1.21, 0.0),
            ..Default::default()
        });
        net.host
            .set_component(
                pawn,
                crate::predict_reconcile_harness_test_fixtures::component(),
            )
            .unwrap();
        // A perceiver with movement alone cannot be an AI damage target.
        let target_health =
            HealthComponent::from_descriptor(net.descriptors[0].health.as_ref().unwrap());
        net.host.set_component(pawn, target_health).unwrap();
        net.host.set_component(pawn, Inventory::default()).unwrap();
        net.host.mark_local_player_pawn(pawn).unwrap();
        net.host.entity_state_mut(pawn).unwrap().set(
            postretro_foundation::FACTION_STATE_FIELD,
            postretro_entities::DEFAULT_ENEMY_FACTION_INDEX,
        );
        Self {
            net,
            runtime: postretro_ai::AiRuntime::noticing_on_sight(),
            scheduler: NpcScheduler::new(NpcPerception::new(30, 32, GhostLinkCells::default())),
            level: three_arenas(),
            pawn,
            world: CollisionWorld::from_triangles_for_test(
                vec![
                    Vec3::new(-500.0, 0.0, -500.0),
                    Vec3::new(500.0, 0.0, -500.0),
                    Vec3::new(500.0, 0.0, 500.0),
                    Vec3::new(-500.0, 0.0, 500.0),
                ],
                vec![[0, 2, 1], [0, 3, 2]],
            ),
            touch: TouchSystem::default(),
            tick: 0,
            descriptor_generation: 0,
            ai_tick_ns: None,
            runs: Vec::new(),
            shots: Vec::new(),
        }
    }
    fn spawn(&mut self, active: bool) -> EntityId {
        let id = self.net.spawn("grunt");
        let mut brain = self
            .net
            .host
            .get_component::<BrainComponent>(id)
            .unwrap()
            .clone();
        brain.schedule_identity = Some(0);
        brain.always_active = if active {
            AlwaysActive::On
        } else {
            AlwaysActive::Off
        };
        self.net.host.set_component(id, brain).unwrap();
        let transform = Transform {
            position: Vec3::new(if active { 45.0 } else { 47.0 }, 1.21, 0.0),
            rotation: Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2),
            ..Default::default()
        };
        self.net.host.set_component(id, transform).unwrap();
        id
    }
    fn hand(&self, id: EntityId) -> &str {
        self.net
            .host
            .npc_equipment(id)
            .unwrap()
            .items()
            .wielded_weapon
            .as_deref()
            .unwrap()
    }
    fn wield(&mut self, subjects: Vec<EntityId>) {
        self.net
            .host
            .queue_npc_equipment_request(NpcEquipmentRequest {
                subjects,
                kind: NpcEquipmentRequestKind::Wield {
                    weapon: "rifle".into(),
                },
            });
    }
    /// One fixed tick. `drop` and `use_press` are the local pawn's buttons.
    /// `death` kills an NPC at a stage boundary: `true` after the AI stage,
    /// `false` in the remote-hit ingest before it.
    fn step(&mut self, drop: bool, use_press: bool, death: Option<(EntityId, bool)>) {
        self.tick += 1;
        self.runs.clear();
        self.shots.clear();
        let registry = Rc::new(RefCell::new(std::mem::take(&mut self.net.host)));
        let runtime = &mut self.runtime;
        let runs = &mut self.runs;
        let shots = &mut self.shots;
        let ai_tick_ns = &mut self.ai_tick_ns;
        let player = postretro_sim::trigger_system::PlayerId::Local(self.pawn);
        simulate_tick_scheduled(
            registry.clone(),
            &self.world,
            &self.net.store,
            None,
            postretro_collision::EnvironmentView::level_only(0.0),
            false,
            f64::from(self.tick) * f64::from(DT),
            (0.0, 0.0),
            &mut ProgressTracker::new(),
            |reg, dt, step, host| {
                let postretro_sim::ai_host::AiStep::Act(inputs) = step else {
                    return postretro_ai::run_ai_step(reg, runtime, dt, step, host);
                };
                runs.extend(
                    reg.iter_with_kind(ComponentKind::Brain)
                        .map(|(id, _)| (id, inputs.schedule.run(id))),
                );
                let start = ai_tick_ns.as_ref().map(|_| std::time::Instant::now());
                let result = postretro_ai::run_ai_tick_with_host(reg, runtime, dt, inputs, host);
                if let Some(start) = start {
                    ai_tick_ns
                        .as_mut()
                        .unwrap()
                        .push(start.elapsed().as_nanos());
                }
                shots.extend(result.projectile_spawns.iter().map(|spawn| {
                    let p = reg
                        .get_component::<ProjectileComponent>(spawn.projectile)
                        .unwrap();
                    (p.owner_pawn, p.source_weapon.clone().unwrap())
                }));
                if let Some((id, true)) = death {
                    settle_death(reg, id);
                }
                result
            },
            Some(ScheduleInput {
                level: &self.level,
                scheduler: &mut self.scheduler,
            }),
            &[],
            &mut crate::kinematic_mover::MoverTickStateTable::default(),
            &[],
            &command(),
            |_| PostMovementCommand {
                aim_origin: Vec3::ZERO,
                aim_direction: Vec3::NEG_Z,
            },
            DT,
            &mut self.touch,
            &mut Default::default(),
            &self.net.descriptors,
            self.descriptor_generation,
            &FactionRegistry::default(),
            &RefCell::new(FactionSentimentState::default()),
            &Default::default(),
            None,
            &postretro_sim::sim::touch::TouchPresses {
                use_pressed: HashMap::from([(player, use_press)]),
                drop_pressed: HashMap::from([(player, drop)]),
                ..Default::default()
            },
            None,
            |reg, _, _| {
                if let Some((id, false)) = death {
                    settle_death(reg, id);
                }
            },
            |_| {},
            postretro_sim::sim::TimingGate::OFF,
        );
        self.net.host = Rc::try_unwrap(registry).ok().unwrap().into_inner();
        postretro_sim::scripting::builtins::npc_mounts::drain_equipment_changes(
            &mut self.net.host,
            &self.net.descriptors,
            &self.net.tables,
            &self.net.store,
        );
    }
    fn packet(&mut self) -> RawSnapshotMessage {
        self.net.packet(self.tick)
    }
    fn receive(&mut self) -> RawSnapshotMessage {
        let raw = self.packet();
        self.net.receive(&raw);
        raw
    }
    fn assert_mirror(&mut self, id: EntityId) {
        assert_eq!(self.net.mounts(id), mounted(&self.net.host, id));
    }
}

#[test]
fn npc_equipment_full_tick_dormant_switch_matches_full_rate_client_hand_and_first_ready_run_fire() {
    let mut s = FullSession::new();
    let dormant = s.spawn(false);
    let active = s.spawn(true);
    s.receive();
    while s.tick < 110 {
        s.step(false, false, None);
        assert!(s.shots.is_empty());
    }
    assert_eq!(s.scheduler.tiers.tier(dormant), Some(NpcTier::Dormant));
    assert_eq!(s.scheduler.tiers.tier(active), Some(NpcTier::Idle));
    s.wield(vec![dormant, active]);
    let mut swaps = HashMap::new();
    let mut ready = HashMap::new();
    while s.tick < 120 {
        s.step(false, false, None);
        if s.tick < 120 {
            assert!(s.shots.is_empty(), "friendly target control");
        }
        for id in [dormant, active] {
            if s.hand(id) == "rifle" {
                swaps.entry(id).or_insert(s.tick);
            }
            if !s.net.host.npc_equipment(id).unwrap().switching() {
                ready.entry(id).or_insert(s.tick);
            }
        }
        let raw = s.receive();
        for record in &raw.records {
            if record.has_npc_equipment {
                assert_eq!(
                    record.npc_equipment.wielded_weapon,
                    if s.tick < 113 { "pistol" } else { "rifle" }
                );
            }
        }
        for id in [dormant, active] {
            s.assert_mirror(id);
        }
        if s.tick == 119 {
            let pawn_position = s
                .net
                .host
                .get_component::<Transform>(s.pawn)
                .unwrap()
                .position;
            for id in [dormant, active] {
                let transform = s.net.host.get_component::<Transform>(id).unwrap();
                let toward = (pawn_position - transform.position).with_y(0.0).normalize();
                assert!(
                    (transform.rotation * Vec3::Z).dot(toward) > 0.999,
                    "both controls face the target before becoming hostile"
                );
            }

            assert!(
                postretro_sim::scripting_systems::health::is_damage_target_eligible(
                    &s.net.host,
                    s.pawn
                )
            );
            s.net.host.entity_state_mut(s.pawn).unwrap().set(
                postretro_foundation::FACTION_STATE_FIELD,
                postretro_entities::PLAYER_FACTION_INDEX,
            );
        }
    }
    // lower_ms 50 and raise_ms 100 (FullSession::new) at 60 Hz: the wield queued
    // after tick 110 applies on 111, the first of three lower ticks, so the hand
    // swaps on 113; the raise starts un-advanced there and its six ticks end on 119.
    // Dormant identity zero next runs, and decides, on tick 120.
    assert_eq!(swaps[&dormant], swaps[&active]);
    assert_eq!(swaps[&dormant], 113);
    assert_eq!(ready[&dormant], ready[&active]);
    assert_eq!(ready[&dormant], 119);
    assert!(
        s.runs
            .contains(&(dormant, AiRun::RunDormant { decide: true })),
        "first actual dormant run after ready is an eligible decide"
    );
    assert!(s.runs.contains(&(active, AiRun::Run)));
    for id in [dormant, active] {
        assert!(
            s.shots
                .iter()
                .any(|(owner, weapon)| *owner == id && weapon == "rifle"),
            "first eligible ready run launches incoming weapon: id={id:?}, dormant={dormant:?}, active={active:?}, runs={:?}, shots={:?}",
            s.runs,
            s.shots
        );
    }
}

#[test]
fn npc_equipment_full_tick_apply_survives_snapshot_cadence_multitick_frames_and_lost_first_change()
{
    for (group, lose_first) in [(1, false), (2, false), (3, false), (3, true)] {
        let mut s = FullSession::new();
        let id = s.spawn(true);
        s.net.host.queue_npc_equipment_request(NpcEquipmentRequest {
            subjects: vec![id],
            kind: NpcEquipmentRequestKind::Equip {
                set: "rifleOnly".into(),
            },
        });
        // Stamped after the queue but before the apply tick: still the old lists.
        let before = s.receive();
        assert_eq!(before.records[0].npc_equipment.wielded_weapon, "pistol");
        let mut dropped = false;
        for _ in 0..3 {
            for _ in 0..group {
                s.step(false, false, None);
            }
            let raw = s.packet();
            for record in &raw.records {
                if record.has_npc_equipment {
                    assert_eq!(record.npc_equipment.wielded_weapon, "rifle");
                    assert_eq!(record.npc_equipment.carried_weapons, ["rifle"]);
                    assert!(record.npc_equipment.worn_gear.is_empty());
                }
            }
            if lose_first && !dropped {
                dropped = true;
                continue;
            }
            s.net.receive(&raw);
            s.assert_mirror(id);
            assert_eq!(s.net.mounts(id), pairs(&[("hand_r", RIFLE_EXO)]));
        }
        assert_eq!(s.hand(id), "rifle");
    }
}

#[test]
fn npc_equipment_full_tick_touch_pickup_and_drop_reconstruct_current_host_and_client_mounts() {
    let mut s = FullSession::new();
    // Holding uses the NPC's own wieldable capability. Its carried weapons
    // remain private canonical items; they create no registry entities.
    let wieldable = s
        .net
        .descriptors
        .iter()
        .find(|descriptor| descriptor.canonical_name.as_deref() == Some("pistol"))
        .unwrap()
        .weapon
        .clone()
        .unwrap();
    s.net.descriptors[0].weapon = Some(wieldable);
    let id = s.spawn(true);
    assert!(
        s.net
            .host
            .has_component_kind(id, ComponentKind::Weapon)
            .unwrap()
    );
    let pawn = *s.net.host.get_component::<Transform>(s.pawn).unwrap();
    let mut item = *s.net.host.get_component::<Transform>(id).unwrap();
    item.position = pawn.position + Vec3::new(0.0, 0.0, -0.6);
    s.net.host.set_component(id, item).unwrap();
    s.receive();
    let spawned = pairs(&[("back", SLING), ("hand_r", PISTOL_EXO), ("head", BACKPACK)]);
    assert_eq!(s.net.mounts(id), spawned);
    s.step(false, true, None);
    assert!(
        s.net.host.is_inventory_owned(id),
        "the real touch stage picked up the NPC"
    );
    assert!(
        !s.net
            .host
            .has_component_kind(id, ComponentKind::Mesh)
            .unwrap()
    );
    s.receive();
    assert_eq!(
        s.net.mounts(id),
        spawned,
        "held records leave the client copy as it was"
    );
    // Equip while held, so the drop must compose from the current items rather
    // than the spawn-time set.
    s.net.host.queue_npc_equipment_request(NpcEquipmentRequest {
        subjects: vec![id],
        kind: NpcEquipmentRequestKind::Equip {
            set: "rifleOnly".into(),
        },
    });
    s.step(false, false, None);
    assert!(s.net.host.is_inventory_owned(id));
    assert_eq!(s.hand(id), "rifle");
    let held = s.net.host.npc_equipment(id).unwrap().items().clone();
    s.step(true, false, None);
    assert!(
        !s.net.host.is_inventory_owned(id),
        "the real drop stage released it"
    );
    assert_eq!(s.net.host.npc_equipment(id).unwrap().items(), &held);
    let raw = s.receive();
    assert!(
        raw.records.iter().any(
            |record| record.has_npc_equipment && record.npc_equipment.wielded_weapon == "rifle"
        )
    );
    s.assert_mirror(id);
    assert_eq!(s.net.mounts(id), pairs(&[("hand_r", RIFLE_EXO)]));
}

#[test]
fn npc_equipment_full_tick_pre_and_post_ai_death_preserve_exact_current_hand_on_client() {
    for after_ai in [false, true] {
        for death_tick in [1, 3, 4] {
            let mut s = FullSession::new();
            let id = s.spawn(true);
            s.receive();
            s.wield(vec![id]);
            while s.tick + 1 < death_tick {
                s.step(false, false, None);
                s.receive();
            }
            s.step(false, false, Some((id, after_ai)));
            // The wield applies on tick 1, the first of three lower ticks
            // (lower_ms 50), so the hand swaps on tick 3: deaths land mid-lower,
            // on the swap tick and mid-raise.
            let expected = if death_tick < 3 { "pistol" } else { "rifle" };
            assert_eq!(s.hand(id), expected);
            assert!(
                s.net.host.npc_death_has_settled(id),
                "real end sweep latched corpse"
            );
            if death_tick == 3 {
                assert_eq!(
                    s.net
                        .host
                        .npc_equipment(id)
                        .unwrap()
                        .switch()
                        .unwrap()
                        .phase,
                    NpcEquipmentSwitchPhase::Raising
                );
            }
            s.receive();
            s.assert_mirror(id);
            for _ in 0..8 {
                s.step(false, false, None);
                s.receive();
                assert_eq!(s.hand(id), expected);
                assert!(!s.net.host.npc_equipment(id).unwrap().switching());
                s.assert_mirror(id);
            }
        }
    }
}

#[test]
fn npc_equipment_builtin_only_fires_cannon_with_empty_hand_on_wire_and_client_draws_no_hand_model()
{
    let mut s = FullSession::new();
    let mut cannon = s
        .net
        .descriptors
        .iter()
        .find(|d| d.canonical_name.as_deref() == Some("rifle"))
        .unwrap()
        .clone();
    cannon.canonical_name = Some("cannon".into());
    s.net.descriptors.push(cannon);
    let d = &mut s.net.descriptors[0];
    d.equipment.as_mut().unwrap()[0].set.weapons = vec!["cannon".into()];
    d.equipment.as_mut().unwrap()[0].set.wield = Some("cannon".into());
    d.mesh.as_mut().unwrap().mounts.as_mut().unwrap().push(
        postretro_entities::data_descriptors::MountDescriptor {
            item: "cannon".into(),
            attachments: None,
            holstered: None,
            muzzle_socket: Some("hand_r".into()),
        },
    );
    // The graph's one attack fires the built-in cannon.
    Arc::make_mut(d.behavior.as_mut().unwrap())
        .attacks
        .get_mut("rifleShot")
        .unwrap()
        .weapon = Some("cannon".into());
    let id = s.spawn(true);
    assert!(
        s.net
            .host
            .npc_equipment(id)
            .unwrap()
            .items()
            .wielded_weapon
            .is_none()
    );
    let raw = s.receive();
    assert!(raw.records[0].npc_equipment.wielded_weapon.is_empty());
    assert_eq!(raw.records[0].npc_equipment.carried_weapons, ["cannon"]);
    assert_eq!(s.net.mounts(id), pairs(&[("head", BACKPACK)]));
    for _ in 0..120 {
        s.step(false, false, None);
        assert!(s.shots.is_empty(), "friendly target control");
    }
    s.net.host.entity_state_mut(s.pawn).unwrap().set(
        postretro_foundation::FACTION_STATE_FIELD,
        postretro_entities::PLAYER_FACTION_INDEX,
    );
    let mut fired = false;
    for _ in 0..90 {
        s.step(false, false, None);
        assert!(
            s.net
                .host
                .npc_equipment(id)
                .unwrap()
                .items()
                .wielded_weapon
                .is_none()
        );
        fired |= s
            .shots
            .iter()
            .any(|(owner, weapon)| *owner == id && weapon == "cannon");
        if fired {
            break;
        }
    }
    assert!(fired, "the built-in cannon fires with nothing in hand");
}

// The staged manifest lane exists only in debug builds.
#[cfg(debug_assertions)]
#[path = "npc_equipment_reload_tests.rs"]
mod reload;

#[path = "npc_equipment_capacity_tests.rs"]
mod capacity;
